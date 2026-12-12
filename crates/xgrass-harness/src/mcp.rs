//! MCP client manager, on-demand tool loading, and resource tools.
//!
//! Every configured server initially exposes only
//! `mcp__{server}__load_tools`. Calling it connects the server, lists its
//! tools, and makes them visible on the next request. Resource tools are always
//! stateless and name their server explicitly.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use rmcp::model::{CallToolRequestParams, ReadResourceRequestParams, Tool as McpTool};
use rmcp::service::RunningService;
use rmcp::transport::{ConfigureCommandExt, StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Map, Value};

use crate::llm::ToolSchema;
use crate::mcp_sse::SseClientTransport;
use crate::tool::{DynamicTools, Tool, ToolContext, ToolOutcome, ToolPipeline};

/// One configured MCP server.
#[derive(Clone, Debug)]
pub struct McpServerConfig {
    pub name: String,
    pub transport: McpTransport,
}

/// Transport selected for one server.
#[derive(Clone, Debug)]
pub enum McpTransport {
    Stdio {
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
        cwd: Option<PathBuf>,
    },
    Http {
        url: String,
        headers: BTreeMap<String, String>,
    },
    /// Legacy HTTP+SSE (2024-11-05): `GET /sse` plus a POST message endpoint.
    Sse {
        url: String,
        headers: BTreeMap<String, String>,
    },
}

/// Which local config file the manager reads.
pub fn config_paths(workdir: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(value) = std::env::var_os("XGRASS_MCP_CONFIG") {
        let path = PathBuf::from(value);
        paths.push(if path.is_absolute() {
            path
        } else {
            workdir.join(path)
        });
    }
    paths.push(workdir.join(".xgrass-chat/mcp.json"));
    paths.push(workdir.join(".mcp.json"));
    if let Some(home) = home {
        paths.push(home.join(".xgrass/mcp.json"));
    }
    paths
}

/// Load enabled servers from the first config file that exists.
pub fn load_configs(workdir: &Path) -> Result<Vec<McpServerConfig>, String> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    for path in config_paths(workdir, home.as_deref()) {
        if !path.is_file() {
            continue;
        }
        let raw = std::fs::read_to_string(&path)
            .map_err(|error| format!("read {}: {error}", path.display()))?;
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let document: Value = serde_json::from_str(raw)
            .map_err(|error| format!("parse {}: {error}", path.display()))?;
        return Ok(parse_config_document(&document));
    }
    Ok(Vec::new())
}

/// Parse a `{ "mcpServers": { ... } }` document into enabled servers.
pub fn parse_config_document(document: &Value) -> Vec<McpServerConfig> {
    let Some(servers) = document.get("mcpServers").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut configs = Vec::new();
    for (name, value) in servers {
        if value.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let declared = value
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|kind| !kind.is_empty());
        let url = value
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|url| !url.is_empty());
        // An explicit `type` decides the transport; files without one keep the
        // old "url means remote" inference.
        let kind = match declared {
            Some("sse") => "sse",
            Some("http" | "streamable-http" | "streamable_http" | "streamableHttp") => "http",
            Some("stdio") => "stdio",
            Some(_) => continue,
            None if url.is_some() => "http",
            None => "stdio",
        };
        match kind {
            "http" | "sse" => {
                let Some(url) = url else {
                    continue;
                };
                let transport = if kind == "sse" {
                    McpTransport::Sse {
                        url: url.to_string(),
                        headers: string_map(value.get("headers")),
                    }
                } else {
                    McpTransport::Http {
                        url: url.to_string(),
                        headers: string_map(value.get("headers")),
                    }
                };
                configs.push(McpServerConfig {
                    name: name.clone(),
                    transport,
                });
            }
            _ => {
                let Some(command) = value.get("command").and_then(Value::as_str) else {
                    continue;
                };
                if command.trim().is_empty() {
                    continue;
                }
                configs.push(McpServerConfig {
                    name: name.clone(),
                    transport: McpTransport::Stdio {
                        command: command.trim().to_string(),
                        args: value
                            .get("args")
                            .and_then(Value::as_array)
                            .map(|args| {
                                args.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_owned)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        env: string_map(value.get("env")),
                        cwd: value
                            .get("cwd")
                            .and_then(Value::as_str)
                            .filter(|cwd| !cwd.is_empty())
                            .map(PathBuf::from),
                    },
                });
            }
        }
    }
    configs
}

fn string_map(value: Option<&Value>) -> BTreeMap<String, String> {
    value
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|value| (key.clone(), value.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Event reported when a server's tool set changes.
#[derive(Clone, Debug)]
pub enum McpEvent {
    ToolsLoaded { server: String, tools: Vec<String> },
    Failed { server: String, message: String },
}

/// Event sink the shells adapt to their wire events.
pub type McpEventSink = Arc<dyn Fn(McpEvent) + Send + Sync>;

/// One remote tool discovered from a server.
#[derive(Clone, Debug)]
struct RemoteTool {
    raw_name: String,
    schema: ToolSchema,
    read_only: bool,
}

struct Connected {
    service: RunningService<RoleClient, ()>,
}

impl Connected {
    fn peer(&self) -> &rmcp::Peer<RoleClient> {
        self.service.peer()
    }
}

/// MCP connections and loaded tool sets.
pub struct McpManager {
    configs: Vec<McpServerConfig>,
    connected: tokio::sync::Mutex<BTreeMap<String, Connected>>,
    loaded: RwLock<BTreeMap<String, Vec<RemoteTool>>>,
    events: McpEventSink,
    timeout: Duration,
}

impl McpManager {
    /// Build a manager over explicit configs.
    pub fn new(configs: Vec<McpServerConfig>, events: McpEventSink) -> Self {
        Self {
            configs,
            connected: tokio::sync::Mutex::new(BTreeMap::new()),
            loaded: RwLock::new(BTreeMap::new()),
            events,
            timeout: Duration::from_secs(20),
        }
    }

    /// Build from the workdir's config file. Config errors are reported, not fatal.
    pub fn from_workdir(workdir: &Path, events: McpEventSink) -> Self {
        match load_configs(workdir) {
            Ok(configs) => Self::new(configs, events),
            Err(message) => {
                events(McpEvent::Failed {
                    server: "<config>".into(),
                    message,
                });
                Self::new(Vec::new(), events)
            }
        }
    }

    /// Configured server names.
    pub fn server_names(&self) -> Vec<String> {
        self.configs
            .iter()
            .map(|config| config.name.clone())
            .collect()
    }

    /// Build the provider that makes load/call tools appear in a pipeline.
    pub fn dynamic_provider(self: &Arc<Self>) -> Arc<dyn DynamicTools> {
        Arc::new(McpDynamic {
            manager: self.clone(),
            allowed: None,
        })
    }

    /// Provider restricted to the named servers (a class blueprint's `mcp`).
    pub fn dynamic_provider_for(self: &Arc<Self>, servers: Vec<String>) -> Arc<dyn DynamicTools> {
        Arc::new(McpDynamic {
            manager: self.clone(),
            allowed: Some(Arc::new(servers.into_iter().collect())),
        })
    }

    /// Whether a configured server name is available in the current class.
    pub fn has_server(&self, server: &str) -> bool {
        self.configs.iter().any(|config| config.name == server)
    }

    fn config(&self, server: &str) -> Option<&McpServerConfig> {
        self.configs.iter().find(|config| config.name == server)
    }

    async fn ensure_connected(&self, server: &str) -> Result<(), String> {
        {
            let connected = self.connected.lock().await;
            if connected.contains_key(server) {
                return Ok(());
            }
        }
        let config = self
            .config(server)
            .ok_or_else(|| format!("unknown MCP server {server:?}"))?;
        let service = tokio::time::timeout(self.timeout, async {
            match &config.transport {
                McpTransport::Stdio {
                    command,
                    args,
                    env,
                    cwd,
                } => {
                    let transport = TokioChildProcess::new(
                        tokio::process::Command::new(command).configure(|process| {
                            process.args(args);
                            process.envs(env);
                            if let Some(cwd) = cwd {
                                process.current_dir(cwd);
                            }
                            // MCP servers run node/npx and friends; keep their
                            // console hidden in the GUI desktop build.
                            #[cfg(windows)]
                            process.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
                        }),
                    )
                    .map_err(|error| format!("spawn MCP server {server:?}: {error}"))?;
                    ().serve(transport)
                        .await
                        .map_err(|error| format!("initialize MCP server {server:?}: {error}"))
                }
                McpTransport::Http { url, headers } => {
                    let mut config =
                        rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig::with_uri(
                            url.clone(),
                        );
                    for (name, value) in headers {
                        if name.eq_ignore_ascii_case("authorization") {
                            config.auth_header = Some(
                                value
                                    .strip_prefix("Bearer ")
                                    .unwrap_or(value)
                                    .to_string(),
                            );
                        } else if let (Ok(name), Ok(value)) = (
                            name.parse::<reqwest::header::HeaderName>(),
                            value.parse::<reqwest::header::HeaderValue>(),
                        ) {
                            config.custom_headers.insert(name, value);
                        }
                    }
                    let transport = StreamableHttpClientTransport::from_config(config);
                    ().serve(transport)
                        .await
                        .map_err(|error| format!("connect MCP server {server:?}: {error}"))
                }
                McpTransport::Sse { url, headers } => {
                    let transport = SseClientTransport::connect(url, headers)
                        .await
                        .map_err(|error| format!("connect MCP server {server:?}: {error}"))?;
                    ().serve(transport)
                        .await
                        .map_err(|error| format!("initialize MCP server {server:?}: {error}"))
                }
            }
        })
        .await
        .map_err(|_| format!("MCP server {server:?} timed out"))??;
        self.connected
            .lock()
            .await
            .insert(server.to_string(), Connected { service });
        Ok(())
    }

    /// Connect a server and list its tools, replacing any previous set.
    pub async fn load_tools(&self, server: &str) -> Result<Vec<String>, String> {
        self.ensure_connected(server).await?;
        let tools = {
            let connected = self.connected.lock().await;
            let service = connected
                .get(server)
                .ok_or_else(|| format!("MCP server {server:?} is not connected"))?;
            service
                .peer()
                .list_all_tools()
                .await
                .map_err(|error| format!("list tools for {server:?}: {error}"))?
        };
        let remote: Vec<RemoteTool> = tools
            .iter()
            .map(|tool| convert_tool(server, tool))
            .collect();
        let names = remote
            .iter()
            .map(|tool| tool.schema.name.clone())
            .collect::<Vec<_>>();
        self.loaded
            .write()
            .expect("loaded lock")
            .insert(server.to_string(), remote);
        (self.events)(McpEvent::ToolsLoaded {
            server: server.to_string(),
            tools: names.clone(),
        });
        Ok(names)
    }

    pub async fn call_tool(
        &self,
        server: &str,
        tool: &str,
        arguments: Value,
    ) -> Result<String, String> {
        self.ensure_connected(server).await?;
        let arguments: Option<Map<String, Value>> = match arguments {
            Value::Object(map) => Some(map),
            Value::Null => None,
            _ => return Err("tool arguments must be an object".into()),
        };
        let connected = self.connected.lock().await;
        let service = connected
            .get(server)
            .ok_or_else(|| format!("MCP server {server:?} is not connected"))?;
        let mut params = CallToolRequestParams::new(tool.to_string());
        params.arguments = arguments;
        let result = service
            .peer()
            .call_tool(params)
            .await
            .map_err(|error| format!("call {server}/{tool}: {error}"))?;
        let mut text = Vec::new();
        for block in &result.content {
            let value = serde_json::to_value(block).unwrap_or(Value::Null);
            match value.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(text_value) = value.get("text").and_then(Value::as_str) {
                        text.push(text_value.to_string());
                    }
                }
                Some("image") => text.push("[image]".into()),
                Some("resource") => text.push(
                    serde_json::to_string(value.get("resource").unwrap_or(&value))
                        .unwrap_or_default(),
                ),
                _ => text.push(value.to_string()),
            }
        }
        if let Some(structured) = result.structured_content {
            text.push(
                serde_json::to_string_pretty(&structured)
                    .unwrap_or_else(|_| structured.to_string()),
            );
        }
        if result.is_error == Some(true) {
            return Err(if text.is_empty() {
                format!("MCP tool {tool} failed")
            } else {
                text.join("\n")
            });
        }
        Ok(text.join("\n"))
    }

    pub async fn list_resources(&self, server: &str) -> Result<Value, String> {
        self.ensure_connected(server).await?;
        let connected = self.connected.lock().await;
        let service = connected
            .get(server)
            .ok_or_else(|| format!("MCP server {server:?} is not connected"))?;
        let resources = service
            .peer()
            .list_all_resources()
            .await
            .map_err(|error| format!("list resources for {server:?}: {error}"))?;
        Ok(serde_json::to_value(resources).unwrap_or(Value::Array(Vec::new())))
    }

    pub async fn list_resource_templates(&self, server: &str) -> Result<Value, String> {
        self.ensure_connected(server).await?;
        let connected = self.connected.lock().await;
        let service = connected
            .get(server)
            .ok_or_else(|| format!("MCP server {server:?} is not connected"))?;
        let templates = service
            .peer()
            .list_all_resource_templates()
            .await
            .map_err(|error| format!("list resource templates for {server:?}: {error}"))?;
        Ok(serde_json::to_value(templates).unwrap_or(Value::Array(Vec::new())))
    }

    pub async fn read_resource(&self, server: &str, uri: &str) -> Result<String, String> {
        self.ensure_connected(server).await?;
        let connected = self.connected.lock().await;
        let service = connected
            .get(server)
            .ok_or_else(|| format!("MCP server {server:?} is not connected"))?;
        let result = service
            .peer()
            .read_resource(ReadResourceRequestParams::new(uri.to_string()))
            .await
            .map_err(|error| format!("read {uri} from {server:?}: {error}"))?;
        let mut text = Vec::new();
        for content in result.contents {
            match content {
                rmcp::model::ResourceContents::TextResourceContents { text: value, .. } => {
                    text.push(value)
                }
                rmcp::model::ResourceContents::BlobResourceContents { blob, .. } => {
                    text.push(format!("[blob base64: {blob}]"))
                }
                _ => {}
            }
        }
        Ok(text.join("\n"))
    }

    fn build_tools(self: &Arc<Self>, allowed: Option<&BTreeSet<String>>) -> Vec<Arc<dyn Tool>> {
        let permit = |server: &str| allowed.is_none_or(|names| names.contains(server));
        let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
        for config in &self.configs {
            if !permit(&config.name) {
                continue;
            }
            tools.push(Arc::new(McpLoadToolsTool {
                manager: self.clone(),
                server: config.name.clone(),
            }));
        }
        let loaded = self.loaded.read().expect("loaded lock").clone();
        for (server, remote_tools) in loaded {
            if !permit(&server) {
                continue;
            }
            for remote in remote_tools {
                tools.push(Arc::new(McpCallTool {
                    manager: self.clone(),
                    server: server.clone(),
                    raw_name: remote.raw_name.clone(),
                    schema: remote.schema.clone(),
                }));
            }
        }
        tools
    }

    /// Namespaced tools whose server annotations mark them read-only.
    pub fn read_only_tool_names(&self) -> std::collections::BTreeSet<String> {
        self.loaded
            .read()
            .expect("loaded lock")
            .values()
            .flatten()
            .filter(|tool| tool.read_only)
            .map(|tool| tool.schema.name.clone())
            .collect()
    }

    /// Every currently registered schema, for UI/event consumers.
    pub fn loaded_schemas(&self) -> BTreeMap<String, Vec<ToolSchema>> {
        self.loaded
            .read()
            .expect("loaded lock")
            .iter()
            .map(|(server, tools)| {
                (
                    server.clone(),
                    tools.iter().map(|tool| tool.schema.clone()).collect(),
                )
            })
            .collect()
    }
}

fn convert_tool(server: &str, tool: &McpTool) -> RemoteTool {
    let raw_name = tool.name.to_string();
    let read_only = tool
        .annotations
        .as_ref()
        .and_then(|annotations| annotations.read_only_hint)
        .unwrap_or(false);
    RemoteTool {
        schema: ToolSchema::new(
            format!("mcp__{server}__{raw_name}"),
            tool.description
                .as_deref()
                .unwrap_or("MCP tool")
                .to_string(),
            Value::Object((*tool.input_schema).clone()),
        ),
        raw_name,
        read_only,
    }
}

struct McpDynamic {
    manager: Arc<McpManager>,
    allowed: Option<Arc<BTreeSet<String>>>,
}

impl DynamicTools for McpDynamic {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self.manager.build_tools(self.allowed.as_deref())
    }
}

/// Reject MCP calls that name a server outside a class allowlist. Dynamic
/// schemas are filtered too; this gate also covers explicit resource reads.
pub struct McpServerAllowlistGate {
    allowed: Arc<BTreeSet<String>>,
}

impl McpServerAllowlistGate {
    pub fn new(servers: Vec<String>) -> Self {
        Self {
            allowed: Arc::new(servers.into_iter().collect()),
        }
    }

    fn server_from_tool(name: &str) -> Option<&str> {
        let rest = name.strip_prefix("mcp__")?;
        let (server, _) = rest.split_once("__")?;
        Some(server)
    }
}

#[async_trait]
impl crate::tool::ToolGate for McpServerAllowlistGate {
    async fn before(
        &self,
        _ctx: &ToolContext,
        call: &crate::tool::ToolCallRequest,
        arguments: &mut Value,
    ) -> Result<(), ToolOutcome> {
        let server = if matches!(
            call.name.as_str(),
            "list_mcp_resources" | "list_mcp_resource_templates" | "read_mcp_resource"
        ) {
            arguments
                .get("server")
                .and_then(Value::as_str)
                .map(str::to_string)
        } else {
            Self::server_from_tool(&call.name).map(str::to_string)
        };
        let Some(server) = server else {
            return Ok(());
        };
        if self.allowed.contains(&server) {
            return Ok(());
        }
        Err(ToolOutcome::failure(
            &call.name,
            "MCP_SERVER_DENIED",
            format!("MCP server {server:?} is not enabled for this worker class"),
        ))
    }
}

struct McpLoadToolsTool {
    manager: Arc<McpManager>,
    server: String,
}

#[async_trait]
impl Tool for McpLoadToolsTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            format!("mcp__{}__load_tools", self.server),
            format!(
                "Load the tools exposed by MCP server \"{}\" into this session. Call this before using that server's tools.",
                self.server
            ),
            json!({
                "type": "object",
                "properties": {},
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        match self.manager.load_tools(&self.server).await {
            Ok(names) => {
                if names.is_empty() {
                    ToolOutcome::success(format!("MCP server \"{}\" exposes no tools", self.server))
                } else {
                    ToolOutcome::success(format!(
                        "Loaded {} tools from MCP server \"{}\":\n{}",
                        names.len(),
                        self.server,
                        names.join("\n")
                    ))
                }
            }
            Err(message) => {
                let name = format!("mcp__{}__load_tools", self.server);
                ToolOutcome::failure(&name, "MCP_LOAD_FAILED", message)
            }
        }
    }
}

struct McpCallTool {
    manager: Arc<McpManager>,
    server: String,
    raw_name: String,
    schema: ToolSchema,
}

#[async_trait]
impl Tool for McpCallTool {
    fn schema(&self) -> ToolSchema {
        self.schema.clone()
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        match self
            .manager
            .call_tool(&self.server, &self.raw_name, args)
            .await
        {
            Ok(text) => ToolOutcome::success(text),
            Err(message) => ToolOutcome::failure(&self.schema.name, "MCP_CALL_FAILED", message),
        }
    }
}

/// `list_mcp_resources` tool.
pub struct ListMcpResourcesTool {
    manager: Arc<McpManager>,
}

/// `list_mcp_resource_templates` tool.
pub struct ListMcpResourceTemplatesTool {
    manager: Arc<McpManager>,
}

/// `read_mcp_resource` tool.
pub struct ReadMcpResourceTool {
    manager: Arc<McpManager>,
}

impl ListMcpResourcesTool {
    pub fn new(manager: Arc<McpManager>) -> Self {
        Self { manager }
    }
}
impl ListMcpResourceTemplatesTool {
    pub fn new(manager: Arc<McpManager>) -> Self {
        Self { manager }
    }
}
impl ReadMcpResourceTool {
    pub fn new(manager: Arc<McpManager>) -> Self {
        Self { manager }
    }
}

#[async_trait]
impl Tool for ListMcpResourcesTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "list_mcp_resources",
            "List resources available from an MCP server.",
            json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string", "description": "Configured MCP server name." },
                    "cursor": { "type": "string", "description": "Continuation cursor returned by this server." }
                },
                "required": ["server"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(server) = args.get("server").and_then(Value::as_str) else {
            return ToolOutcome::failure(
                "list_mcp_resources",
                "INVALID_ARGUMENTS",
                "missing server",
            );
        };
        match self.manager.list_resources(server).await {
            Ok(value) => {
                ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default())
            }
            Err(message) => ToolOutcome::failure("list_mcp_resources", "MCP_FAILED", message),
        }
    }
}

#[async_trait]
impl Tool for ListMcpResourceTemplatesTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "list_mcp_resource_templates",
            "List parameterized resource URI templates from an MCP server.",
            json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string", "description": "Configured MCP server name." },
                    "cursor": { "type": "string", "description": "Continuation cursor returned by this server." }
                },
                "required": ["server"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(server) = args.get("server").and_then(Value::as_str) else {
            return ToolOutcome::failure(
                "list_mcp_resource_templates",
                "INVALID_ARGUMENTS",
                "missing server",
            );
        };
        match self.manager.list_resource_templates(server).await {
            Ok(value) => {
                ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default())
            }
            Err(message) => {
                ToolOutcome::failure("list_mcp_resource_templates", "MCP_FAILED", message)
            }
        }
    }
}

#[async_trait]
impl Tool for ReadMcpResourceTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "read_mcp_resource",
            "Read an MCP resource by URI from the named server. Use a listed URI or an expanded resource template.",
            json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string", "description": "Configured MCP server name." },
                    "uri": { "type": "string", "description": "Resource URI to read." }
                },
                "required": ["server", "uri"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(server) = args.get("server").and_then(Value::as_str) else {
            return ToolOutcome::failure(
                "read_mcp_resource",
                "INVALID_ARGUMENTS",
                "missing server",
            );
        };
        let Some(uri) = args.get("uri").and_then(Value::as_str) else {
            return ToolOutcome::failure("read_mcp_resource", "INVALID_ARGUMENTS", "missing uri");
        };
        match self.manager.read_resource(server, uri).await {
            Ok(text) => ToolOutcome::success(text),
            Err(message) => ToolOutcome::failure("read_mcp_resource", "MCP_FAILED", message),
        }
    }
}

/// Register the resource tools over one manager.
pub fn register_resource_tools(pipeline: &mut ToolPipeline, manager: Arc<McpManager>) {
    pipeline.register(Arc::new(ListMcpResourcesTool::new(manager.clone())));
    pipeline.register(Arc::new(ListMcpResourceTemplatesTool::new(manager.clone())));
    pipeline.register(Arc::new(ReadMcpResourceTool::new(manager)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_parses_stdio_and_http_and_skips_disabled() {
        let document = json!({
            "mcpServers": {
                "local": { "command": "node", "args": ["s.js"], "env": { "A": "b" } },
                "remote": { "url": "https://example.test/mcp", "headers": { "Authorization": "Bearer x" } },
                "sse": { "type": "sse", "url": "https://example.test/sse" },
                "explicit": { "type": "stdio", "command": "node", "args": ["e.js"] },
                "off": { "command": "x", "enabled": false }
            }
        });
        let configs = parse_config_document(&document);
        assert_eq!(configs.len(), 4);
        assert!(configs.iter().any(|config| matches!(
            &config.transport,
            McpTransport::Stdio { command, .. } if command == "node"
        )));
        assert!(configs.iter().any(|config| matches!(
            &config.transport,
            McpTransport::Http { url, .. } if url.contains("example.test/mcp")
        )));
        assert!(configs.iter().any(|config| matches!(
            &config.transport,
            McpTransport::Sse { url, .. } if url.contains("example.test/sse")
        )));
        assert!(configs.iter().any(|config| config.name == "explicit"));
    }

    #[test]
    fn config_search_ignores_retired_paths() {
        let workdir = Path::new("D:/work");
        let paths = config_paths(workdir, None);
        assert!(paths
            .iter()
            .any(|path| path.ends_with(".xgrass-chat/mcp.json")));
        assert!(paths.iter().any(|path| path.ends_with(".mcp.json")));
        assert!(!paths
            .iter()
            .any(|path| path.to_string_lossy().contains(".rpi")));
    }

    #[test]
    fn tool_names_are_namespaced() {
        let mut tool = McpTool::default();
        tool.name = "read".into();
        tool.description = Some("Read".into());
        tool.input_schema = Arc::new(Map::new());
        let converted = convert_tool("docs", &tool);
        assert_eq!(converted.schema.name, "mcp__docs__read");
        assert!(!converted.read_only);
    }

    #[tokio::test]
    async fn manager_with_no_config_exposes_load_tools_per_server() {
        let events: McpEventSink = Arc::new(|_| {});
        let manager = Arc::new(McpManager::new(
            vec![McpServerConfig {
                name: "docs".into(),
                transport: McpTransport::Stdio {
                    command: "true".into(),
                    args: vec![],
                    env: BTreeMap::new(),
                    cwd: None,
                },
            }],
            events,
        ));
        let tools = manager.build_tools(None);
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].schema().name, "mcp__docs__load_tools");
    }
}
