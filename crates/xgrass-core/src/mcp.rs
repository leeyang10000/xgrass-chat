//! MCP support backed by `rpi-mcp-core`.
//!
//! Every enabled server's tools are registered directly as `mcp__server__tool`
//! agent tools at rebuild time, so the model calls them like any other tool.
//! `mcp_resource` stays separate because resources are not tools. Configuration
//! is `XGRASS_MCP_CONFIG`, then `<workdir>/.xgrass-chat/mcp.json`, then the
//! legacy `.rpi/mcp.json`, `.mcp.json`, `~/.rpi/agent/mcp.json` and
//! `~/.xgrass/mcp.json` files.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rpi_mcp_core::{ClientIdentity, Control, CoreRequestContext, McpRuntime};
use serde::Deserialize;
use serde_json::{json, Map, Value};

/// A cheap upper bound so an unreachable server cannot stall startup.
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(8);

/// One MCP tool discovered at rebuild time.
#[derive(Clone, Debug)]
pub struct McpToolSpec {
    pub server: String,
    pub raw_name: String,
    /// `mcp__{server}__{raw}` with illegal characters replaced by `_`.
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// One env/header pair coming back from the settings UI. An empty value on an
/// existing key keeps the stored secret instead of clearing it.
#[derive(Clone, Debug, Deserialize)]
pub struct McpKeyValueInput {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
}

/// Create or update one server in `mcp.json`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerInput {
    pub name: String,
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: Vec<McpKeyValueInput>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: Vec<McpKeyValueInput>,
}

#[derive(Default)]
struct Discovery {
    tools: Vec<McpToolSpec>,
    errors: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct McpManager {
    inner: Arc<Inner>,
}

struct Inner {
    runtime: McpRuntime,
    workdir: PathBuf,
    source_config_path: Option<PathBuf>,
    discovery: Mutex<Discovery>,
}

impl McpManager {
    pub fn new(workdir: PathBuf) -> Self {
        let source_config_path = resolve_config_path(&workdir);
        let runtime = McpRuntime::with_identity(ClientIdentity::new(
            "xgrass-chat",
            env!("CARGO_PKG_VERSION"),
        ));
        Self {
            inner: Arc::new(Inner {
                runtime,
                workdir,
                source_config_path,
                discovery: Mutex::new(Discovery::default()),
            }),
        }
    }

    /// The active config file. The cached path is preferred, but a file created
    /// after this manager was built is picked up from the discovery chain.
    pub fn config_path(&self) -> Option<PathBuf> {
        self.inner
            .source_config_path
            .clone()
            .or_else(|| resolve_config_path(&self.inner.workdir))
    }

    /// The file a settings edit writes to: the existing discovery-chain file,
    /// otherwise `<workdir>/.xgrass-chat/mcp.json`.
    fn write_path(&self) -> PathBuf {
        self.config_path()
            .unwrap_or_else(|| project_config_path(&self.inner.workdir))
    }

    /// Settings view. Secret-looking env/header values are never echoed; the
    /// UI only sees that a value exists and can keep it by sending an empty one.
    pub fn meta(&self) -> Value {
        let mut servers = Vec::new();
        let mut config_error = Value::Null;
        match self.read_doc() {
            Ok(Some((_, doc))) => {
                if let Some(map) = doc.get("mcpServers").and_then(Value::as_object) {
                    for (name, server) in map {
                        let http = server.get("url").and_then(Value::as_str).is_some();
                        let transport = if http { "http" } else { "stdio" };
                        let enabled = server
                            .get("enabled")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        let error = self
                            .inner
                            .discovery
                            .lock()
                            .expect("mcp discovery lock")
                            .errors
                            .iter()
                            .find(|(key, _)| key == name)
                            .map(|(_, error)| error.clone());
                        servers.push(json!({
                            "name": name,
                            "transport": transport,
                            "enabled": enabled,
                            "command": server.get("command").and_then(Value::as_str),
                            "args": server.get("args").and_then(Value::as_array).cloned().unwrap_or_default(),
                            "cwd": server.get("cwd").and_then(Value::as_str),
                            "env": key_value_view(server.get("env")),
                            "url": server.get("url").and_then(Value::as_str),
                            "headers": key_value_view(server.get("headers")),
                            "error": error,
                        }));
                    }
                }
            }
            Ok(None) => {}
            Err(error) => config_error = json!(error),
        }
        let tools = self
            .inner
            .discovery
            .lock()
            .expect("mcp discovery lock")
            .tools
            .iter()
            .map(|tool| tool.name.clone())
            .collect::<Vec<_>>();
        json!({
            "configPath": self.config_path().map(|p| p.to_string_lossy().into_owned()),
            "error": config_error,
            "servers": servers,
            "tools": tools,
        })
    }

    /// Tool specs from the last discovery pass, for a rebuild that did not
    /// change MCP configuration (e.g. a skill edit).
    pub fn tool_specs(&self) -> Vec<McpToolSpec> {
        self.inner
            .discovery
            .lock()
            .expect("mcp discovery lock")
            .tools
            .clone()
    }

    pub async fn list(&self, params: Value) -> Result<Value, String> {
        let manager = self.clone();
        tokio::task::spawn_blocking(move || {
            let params = manager.prepare(params)?;
            manager
                .inner
                .runtime
                .list(&manager.context(), &params, &Control::default())
        })
        .await
        .map_err(|error| format!("MCP task failed: {error}"))?
    }

    pub async fn call(&self, params: Value) -> Result<Value, String> {
        let manager = self.clone();
        tokio::task::spawn_blocking(move || {
            let params = manager.prepare(params)?;
            manager.inner.runtime.call_checked(
                &manager.context(),
                &params,
                &Control::default(),
                |_tool, _arguments| Ok(()),
            )
        })
        .await
        .map_err(|error| format!("MCP task failed: {error}"))?
    }

    pub async fn resource(&self, params: Value) -> Result<Value, String> {
        let manager = self.clone();
        tokio::task::spawn_blocking(move || {
            let params = manager.prepare(params)?;
            manager
                .inner
                .runtime
                .resources(&manager.context(), &params, &Control::default())
        })
        .await
        .map_err(|error| format!("MCP task failed: {error}"))?
    }

    /// Connect to every enabled server (with a timeout) and collect its tools.
    /// A failure is recorded for the settings view instead of failing rebuild.
    pub async fn discover(&self) -> Vec<McpToolSpec> {
        let mut specs = Vec::new();
        let mut errors = Vec::new();
        let servers = self.enabled_servers();
        // Probe enabled servers concurrently so one slow/hung server only costs
        // the discovery timeout, not a multiple of it.
        let probes = servers.into_iter().map(|server| {
            let manager = self.clone();
            async move {
                let outcome = tokio::time::timeout(
                    DISCOVERY_TIMEOUT,
                    manager.list(json!({ "server": server })),
                )
                .await;
                (server, outcome)
            }
        });
        for (server, outcome) in futures::future::join_all(probes).await {
            match outcome {
                Ok(Ok(value)) => {
                    let Some(tools) = value.get("tools").and_then(Value::as_array) else {
                        continue;
                    };
                    for tool in tools {
                        let raw = tool
                            .get("name")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|name| !name.is_empty());
                        let Some(raw) = raw else { continue };
                        let description = tool
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .trim()
                            .to_string();
                        let input_schema = normalize_schema(tool.get("inputSchema"));
                        specs.push(McpToolSpec {
                            server: server.clone(),
                            raw_name: raw.to_string(),
                            name: public_tool_name(&server, raw),
                            description,
                            input_schema,
                        });
                    }
                }
                Ok(Err(error)) => errors.push((server, error)),
                Err(_) => errors.push((
                    server,
                    format!("连接超时（{} 秒），工具未注册", DISCOVERY_TIMEOUT.as_secs()),
                )),
            }
        }
        // Two raw names can sanitize to the same public name; keep the first.
        let mut seen = HashSet::new();
        specs.retain(|spec| seen.insert(spec.name.clone()));
        *self.inner.discovery.lock().expect("mcp discovery lock") = Discovery {
            tools: specs.clone(),
            errors,
        };
        specs
    }

    /// Enabled server names from the driver file, in a stable order.
    pub fn enabled_servers(&self) -> Vec<String> {
        let Ok(Some((_, doc))) = self.read_doc() else {
            return Vec::new();
        };
        doc.get("mcpServers")
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .filter(|(_, server)| {
                        server
                            .get("enabled")
                            .and_then(Value::as_bool)
                            .unwrap_or(true)
                    })
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Create or update one server, then return nothing (the caller rebuilds).
    pub fn save_server(&self, input: McpServerInput) -> Result<(), String> {
        let name = input.name.trim().to_string();
        validate_server_name(&name)?;
        let transport = input.transport.trim();
        if transport != "stdio" && transport != "http" {
            return Err("MCP 传输方式只能是 stdio 或 http".into());
        }
        let path = self.write_path();
        let mut doc = self.read_doc_for_write(&path)?;
        ensure_servers_object(&mut doc)?;
        let servers = doc
            .get_mut("mcpServers")
            .and_then(Value::as_object_mut)
            .expect("mcpServers is an object");

        let existing = servers
            .get(&name)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut entry = Map::new();
        entry.insert("enabled".into(), json!(input.enabled.unwrap_or(true)));
        if transport == "stdio" {
            let command = input.command.trim();
            if command.is_empty() {
                return Err("Local command 的 command 不能为空".into());
            }
            entry.insert("command".into(), json!(command));
            let args: Vec<String> = input
                .args
                .into_iter()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .collect();
            if !args.is_empty() {
                entry.insert("args".into(), json!(args));
            }
            if let Some(cwd) = input
                .cwd
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                entry.insert("cwd".into(), json!(cwd));
            }
            let env = merge_pairs(existing.get("env"), input.env)?;
            if !env.is_empty() {
                entry.insert("env".into(), Value::Object(env));
            }
        } else {
            let url = input.url.trim();
            if url.is_empty() {
                return Err("URL 不能为空".into());
            }
            entry.insert("url".into(), json!(url));
            let headers = merge_pairs(existing.get("headers"), input.headers)?;
            if !headers.is_empty() {
                entry.insert("headers".into(), Value::Object(headers));
            }
        }
        // Preserve unrelated keys (timeout, exposure, toolPolicy, kind, ...)
        // and let the two transport families replace each other cleanly.
        for (key, value) in existing {
            if entry.contains_key(&key) {
                continue;
            }
            let transport_key = matches!(
                key.as_str(),
                "command" | "args" | "env" | "cwd" | "url" | "headers"
            );
            if transport_key {
                continue;
            }
            entry.insert(key, value);
        }
        servers.insert(name, Value::Object(entry));
        write_doc(&path, &doc)
    }

    /// Flip one server's `enabled` flag.
    pub fn toggle_server(&self, name: &str, enabled: bool) -> Result<(), String> {
        let name = name.trim();
        let path = self.write_path();
        let mut doc = self.read_doc_for_write(&path)?;
        let server = doc
            .get_mut("mcpServers")
            .and_then(Value::as_object_mut)
            .and_then(|servers| servers.get_mut(name))
            .and_then(Value::as_object_mut)
            .ok_or_else(|| format!("MCP 服务器 {name} 不存在"))?;
        server.insert("enabled".into(), json!(enabled));
        write_doc(&path, &doc)
    }

    /// Remove one server.
    pub fn delete_server(&self, name: &str) -> Result<(), String> {
        let name = name.trim();
        let path = self.write_path();
        let mut doc = self.read_doc_for_write(&path)?;
        let removed = doc
            .get_mut("mcpServers")
            .and_then(Value::as_object_mut)
            .and_then(|servers| servers.remove(name))
            .is_some();
        if !removed {
            return Err(format!("MCP 服务器 {name} 不存在"));
        }
        write_doc(&path, &doc)
    }

    fn context(&self) -> CoreRequestContext {
        CoreRequestContext {
            scope: "xgrass-chat".to_string(),
            cwd: self.inner.workdir.clone(),
        }
    }

    fn prepare(&self, mut params: Value) -> Result<Value, String> {
        if !params.is_object() {
            params = json!({});
        }
        if params.get("configPath").is_none() && params.get("url").is_none() {
            let path = self.config_path().ok_or_else(|| {
                format!(
                    "MCP config not found; create {}/.xgrass-chat/mcp.json or set XGRASS_MCP_CONFIG",
                    self.inner.workdir.display()
                )
            })?;
            let path = normalized_config_path(&path)
                .ok_or_else(|| format!("MCP config not readable: {}", path.display()))?;
            params["configPath"] = json!(path.to_string_lossy());
        }
        Ok(params)
    }

    fn read_doc(&self) -> Result<Option<(PathBuf, Value)>, String> {
        let Some(path) = self.config_path() else {
            return Ok(None);
        };
        let Some(readable) = normalized_config_path(&path) else {
            return Ok(None);
        };
        let text = std::fs::read_to_string(&readable)
            .map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
        if text.trim().is_empty() {
            return Ok(Some((path, json!({ "mcpServers": {} }))));
        }
        let doc: Value = serde_json::from_str(&text)
            .map_err(|error| format!("解析 {} 失败：{error}", path.display()))?;
        Ok(Some((path, doc)))
    }

    fn read_doc_for_write(&self, path: &Path) -> Result<Value, String> {
        if !path.is_file() {
            return Ok(json!({ "mcpServers": {} }));
        }
        let bytes = std::fs::read(path)
            .map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
        let text = String::from_utf8_lossy(&bytes);
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        if text.trim().is_empty() {
            return Ok(json!({ "mcpServers": {} }));
        }
        serde_json::from_str(text).map_err(|error| format!("解析 {} 失败：{error}", path.display()))
    }
}

/// View of an env/header map. Secret-looking values are replaced by a flag.
fn key_value_view(map: Option<&Value>) -> Value {
    let Some(map) = map.and_then(Value::as_object) else {
        return json!([]);
    };
    Value::Array(
        map.iter()
            .map(|(key, value)| {
                let text = value.as_str().unwrap_or_default();
                if looks_secret(key) {
                    json!({ "key": key, "hasValue": !text.is_empty() })
                } else {
                    json!({ "key": key, "value": text })
                }
            })
            .collect(),
    )
}

fn looks_secret(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    [
        "KEY",
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASS",
        "AUTH",
        "CREDENTIAL",
        "COOKIE",
    ]
    .iter()
    .any(|needle| upper.contains(needle))
}

fn merge_pairs(
    existing: Option<&Value>,
    incoming: Vec<McpKeyValueInput>,
) -> Result<Map<String, Value>, String> {
    let old = existing.and_then(Value::as_object);
    let mut out = Map::new();
    for pair in incoming {
        let key = pair.key.trim();
        if key.is_empty() {
            continue;
        }
        let value = if pair.value.is_empty() {
            old.and_then(|map| map.get(key))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        } else {
            pair.value
        };
        out.insert(key.to_string(), Value::String(value));
    }
    Ok(out)
}

fn ensure_servers_object(doc: &mut Value) -> Result<(), String> {
    if !doc.is_object() {
        *doc = json!({});
    }
    let root = doc.as_object_mut().expect("doc is an object");
    let servers = root.entry("mcpServers").or_insert_with(|| json!({}));
    if !servers.is_object() {
        return Err("mcp.json 的 mcpServers 必须是对象".into());
    }
    Ok(())
}

fn write_doc(path: &Path, doc: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建 {} 失败：{error}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(doc)
        .map_err(|error| format!("序列化 mcp.json 失败：{error}"))?;
    std::fs::write(path, format!("{text}\n"))
        .map_err(|error| format!("写入 {} 失败：{error}", path.display()))
}

fn validate_server_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err("MCP 服务器名只能包含字母、数字、- 和 _".into());
    }
    Ok(())
}

/// `mcp__{server}__{raw}`, replacing characters that are not valid in a tool
/// name. This is the shape DSH registers so the model sees the server too.
fn public_tool_name(server: &str, raw: &str) -> String {
    let sanitize = |value: &str| {
        value
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                    character
                } else {
                    '_'
                }
            })
            .collect::<String>()
    };
    format!("mcp__{}__{}", sanitize(server), sanitize(raw))
}

fn normalize_schema(schema: Option<&Value>) -> Value {
    match schema {
        Some(value @ Value::Object(map))
            if map.get("type").and_then(Value::as_str) == Some("object") =>
        {
            value.clone()
        }
        _ => json!({ "type": "object", "properties": {} }),
    }
}

/// `serde_json` and the MCP runtime reject a UTF-8 BOM, but Windows editors
/// commonly add one. Return the original path when clean, otherwise a
/// BOM-free copy under the temp directory keyed by the source path.
fn normalized_config_path(path: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(path).ok()?;
    if !bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Some(path.to_path_buf());
    }
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    let dir = std::env::temp_dir().join("xgrass-mcp");
    std::fs::create_dir_all(&dir).ok()?;
    let target = dir.join(format!("{:016x}.json", hasher.finish()));
    std::fs::write(&target, &bytes[3..]).ok()?;
    Some(target)
}

fn project_config_path(workdir: &Path) -> PathBuf {
    workdir.join(crate::config::XGRASS_DIR_NAME).join("mcp.json")
}

fn resolve_config_path(workdir: &Path) -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("XGRASS_MCP_CONFIG").filter(|value| !value.is_empty()) {
        let path = PathBuf::from(value);
        return Some(if path.is_absolute() {
            path
        } else {
            workdir.join(path)
        });
    }

    let project = project_config_path(workdir);
    if project.is_file() {
        return Some(project);
    }
    // Legacy layouts remain read-only fallbacks. Writes go back to the file
    // that was discovered, so an existing `.rpi/mcp.json` is never duplicated.
    let legacy = workdir.join(".rpi/mcp.json");
    if legacy.is_file() {
        return Some(legacy);
    }
    let project_root = workdir.join(".mcp.json");
    if project_root.is_file() {
        return Some(project_root);
    }

    if let Some(home) = home_dir() {
        let global = home.join(".rpi/agent/mcp.json");
        if global.is_file() {
            return Some(global);
        }
        let xgrass = home.join(".xgrass/mcp.json");
        if xgrass.is_file() {
            return Some(xgrass);
        }
    }
    None
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use uuid::Uuid;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("xgrass-mcp-{}", Uuid::new_v4()))
    }

    #[tokio::test]
    async fn lists_configured_servers_without_starting_them() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join(".rpi")).unwrap();
        std::fs::write(
            dir.join(".rpi/mcp.json"),
            r#"{
                "mcpServers": {
                    "docs": {"command": "node", "args": ["server.js"]},
                    "remote": {"url": "https://example.test/mcp"}
                }
            }"#,
        )
        .unwrap();

        let manager = McpManager::new(dir.clone());
        let meta = manager.meta();
        assert!(meta["configPath"].as_str().unwrap().ends_with("mcp.json"));
        assert_eq!(meta["servers"].as_array().unwrap().len(), 2);
        assert_eq!(meta["servers"][0]["name"], "docs");
        assert_eq!(meta["servers"][0]["transport"], "stdio");
        assert_eq!(meta["servers"][1]["transport"], "http");

        let listed = manager.list(json!({})).await.unwrap();
        let servers = listed["servers"].as_array().unwrap();
        assert!(servers.iter().any(|value| value["server"] == "docs"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn missing_config_is_a_clear_tool_error() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let manager = McpManager::new(dir.clone());
        let error = manager.list(json!({})).await.unwrap_err();
        assert!(error.contains("MCP config not found"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_servers_creates_and_updates_the_config() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let manager = McpManager::new(dir.clone());

        manager
            .save_server(McpServerInput {
                name: "docs".into(),
                transport: "stdio".into(),
                enabled: Some(true),
                command: "node".into(),
                args: vec!["server.js".into()],
                cwd: None,
                env: vec![McpKeyValueInput {
                    key: "DOCS_TOKEN".into(),
                    value: "secret".into(),
                }],
                url: String::new(),
                headers: vec![],
            })
            .unwrap();
        let path = dir.join(".xgrass-chat/mcp.json");
        assert!(path.is_file());
        let meta = manager.meta();
        assert_eq!(meta["servers"][0]["name"], "docs");
        assert_eq!(meta["servers"][0]["transport"], "stdio");
        // A secret env value is not echoed back verbatim.
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("secret"));
        assert_eq!(meta["servers"][0]["env"][0]["key"], "DOCS_TOKEN");
        assert_eq!(meta["servers"][0]["env"][0]["hasValue"], true);
        assert!(meta["servers"][0]["env"][0].get("value").is_none());

        // Editing with an empty value keeps the stored secret.
        manager
            .save_server(McpServerInput {
                name: "docs".into(),
                transport: "stdio".into(),
                enabled: Some(false),
                command: "node".into(),
                args: vec![],
                cwd: Some("/tmp".into()),
                env: vec![McpKeyValueInput {
                    key: "DOCS_TOKEN".into(),
                    value: String::new(),
                }],
                url: String::new(),
                headers: vec![],
            })
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("secret"));
        assert!(text.contains("\"cwd\": \"/tmp\""));
        let meta = manager.meta();
        assert_eq!(meta["servers"][0]["enabled"], false);

        // Toggle and delete.
        manager.toggle_server("docs", true).unwrap();
        assert_eq!(manager.meta()["servers"][0]["enabled"], true);
        manager.delete_server("docs").unwrap();
        assert!(manager.meta()["servers"].as_array().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_a_server_updates_an_existing_legacy_config_in_place() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join(".rpi")).unwrap();
        let legacy = dir.join(".rpi/mcp.json");
        std::fs::write(
            &legacy,
            r#"{"mcpServers":{"docs":{"command":"node","args":["old.js"]}}}"#,
        )
        .unwrap();
        let manager = McpManager::new(dir.clone());
        manager
            .save_server(McpServerInput {
                name: "docs".into(),
                transport: "stdio".into(),
                enabled: Some(true),
                command: "node".into(),
                args: vec!["new.js".into()],
                cwd: None,
                env: vec![],
                url: String::new(),
                headers: vec![],
            })
            .unwrap();
        let text = std::fs::read_to_string(&legacy).unwrap();
        assert!(text.contains("new.js"));
        assert!(!dir.join(".xgrass-chat/mcp.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_server_keeps_unknown_keys_and_masks_headers() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join(".rpi")).unwrap();
        std::fs::write(
            dir.join(".rpi/mcp.json"),
            r#"{"mcpServers":{"remote":{"url":"https://old.test/mcp","timeout":12,"exposure":"direct","headers":{"Authorization":"Bearer x"}}}}"#,
        )
        .unwrap();
        let manager = McpManager::new(dir.clone());
        manager
            .save_server(McpServerInput {
                name: "remote".into(),
                transport: "http".into(),
                enabled: Some(true),
                command: String::new(),
                args: vec![],
                cwd: None,
                env: vec![],
                url: "https://new.test/mcp".into(),
                headers: vec![McpKeyValueInput {
                    key: "Authorization".into(),
                    value: String::new(),
                }],
            })
            .unwrap();
        let text = std::fs::read_to_string(dir.join(".rpi/mcp.json")).unwrap();
        assert!(text.contains("new.test"));
        assert!(text.contains("\"timeout\": 12"));
        assert!(text.contains("\"exposure\": \"direct\""));
        assert!(text.contains("Bearer x"));
        let meta = manager.meta();
        assert_eq!(meta["servers"][0]["headers"][0]["key"], "Authorization");
        assert_eq!(meta["servers"][0]["headers"][0]["hasValue"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn public_tool_names_follow_the_dsh_shape() {
        assert_eq!(public_tool_name("fake", "echo"), "mcp__fake__echo");
        assert_eq!(
            public_tool_name("my-server", "echo/中文"),
            "mcp__my-server__echo___"
        );
    }

    #[tokio::test]
    async fn calls_a_stdio_server_end_to_end() {
        // The desktop app already requires Node for the Tauri CLI; skip on
        // machines without it rather than failing the core test suite.
        if std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }

        let dir = temp_dir();
        std::fs::create_dir_all(dir.join(".rpi")).unwrap();
        let server = dir.join("fake-mcp.js");
        std::fs::write(
            &server,
            r#"
const readline = require('readline');
const rl = readline.createInterface({ input: process.stdin });
const send = (value) => process.stdout.write(JSON.stringify(value) + '\n');
rl.on('line', (line) => {
  let request;
  try { request = JSON.parse(line); } catch { return; }
  const id = request.id;
  if (request.method === 'initialize') {
    send({ jsonrpc: '2.0', id, result: {
      protocolVersion: '2025-06-18',
      capabilities: { tools: {} },
      serverInfo: { name: 'fake', version: '1.0.0' }
    }});
  } else if (request.method === 'tools/list') {
    send({ jsonrpc: '2.0', id, result: { tools: [{
      name: 'echo',
      description: 'Echo text',
      inputSchema: { type: 'object', properties: { text: { type: 'string' } }, required: ['text'] }
    }]}});
  } else if (request.method === 'tools/call') {
    send({ jsonrpc: '2.0', id, result: {
      content: [{ type: 'text', text: 'echo:' + request.params.arguments.text }]
    }});
  } else if (request.method === 'notifications/initialized') {
    // no response
  } else if (id !== undefined) {
    send({ jsonrpc: '2.0', id, result: {} });
  }
});
"#,
        )
        .unwrap();
        std::fs::write(
            dir.join(".rpi/mcp.json"),
            serde_json::to_string_pretty(&json!({
                "mcpServers": {
                    "fake": {
                        "command": "node",
                        "args": [server.to_string_lossy()],
                        "timeout": 10
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let manager = McpManager::new(dir.clone());
        let listed = manager.list(json!({"server": "fake"})).await.unwrap();
        assert_eq!(listed["tools"][0]["name"], "echo");

        let called = manager
            .call(json!({
                "server": "fake",
                "tool": "echo",
                "arguments": {"text": "hello"}
            }))
            .await
            .unwrap();
        assert_eq!(called["content"][0]["text"], "echo:hello");

        drop(manager);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn discovers_enabled_servers_as_direct_tools() {
        if std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }

        let dir = temp_dir();
        std::fs::create_dir_all(dir.join(".rpi")).unwrap();
        let server = dir.join("fake-mcp.js");
        std::fs::write(
            &server,
            r#"
const readline = require('readline');
const rl = readline.createInterface({ input: process.stdin });
const send = (value) => process.stdout.write(JSON.stringify(value) + '\n');
rl.on('line', (line) => {
  let request;
  try { request = JSON.parse(line); } catch { return; }
  const id = request.id;
  if (request.method === 'initialize') {
    send({ jsonrpc: '2.0', id, result: {
      protocolVersion: '2025-06-18', capabilities: { tools: {} },
      serverInfo: { name: 'fake', version: '1.0.0' }
    }});
  } else if (request.method === 'tools/list') {
    send({ jsonrpc: '2.0', id, result: { tools: [{
      name: 'echo', description: 'Echo text',
      inputSchema: { type: 'object', properties: { text: { type: 'string' } } }
    }]}});
  } else if (request.method === 'tools/call') {
    send({ jsonrpc: '2.0', id, result: {
      content: [{ type: 'text', text: 'echo:' + request.params.arguments.text }]
    }});
  } else if (request.method === 'notifications/initialized') {
  } else if (id !== undefined) {
    send({ jsonrpc: '2.0', id, result: {} });
  }
});
"#,
        )
        .unwrap();
        std::fs::write(
            dir.join(".rpi/mcp.json"),
            serde_json::to_string_pretty(&json!({
                "mcpServers": {
                    "fake": { "command": "node", "args": [server.to_string_lossy()], "timeout": 10 },
                    "off": { "command": "node", "args": ["missing.js"], "enabled": false }
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let manager = McpManager::new(dir.clone());
        let tools = manager.discover().await;
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "mcp__fake__echo");
        assert_eq!(tools[0].raw_name, "echo");
        assert_eq!(tools[0].input_schema["type"], "object");
        assert_eq!(manager.meta()["tools"][0], "mcp__fake__echo");
        // Disabled servers are never contacted.
        assert_eq!(manager.meta()["servers"][1]["name"], "off");
        assert!(manager.meta()["servers"][1]["error"].is_null());

        // The discovered spec can execute as a normal agent tool.
        let tool = crate::tools::McpTool::new(manager.clone(), &tools[0]);
        let result = tool
            .execute(
                "call-echo",
                json!({ "text": "hello" }),
                tokio_util::sync::CancellationToken::new(),
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        assert_eq!(
            result.details["mcp"]["content"][0]["text"],
            serde_json::json!("echo:hello")
        );

        drop(manager);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
