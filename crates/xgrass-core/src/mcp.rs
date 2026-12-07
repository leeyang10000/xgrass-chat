//! MCP support backed by `rpi-mcp-core`.
//!
//! The model sees the standard `mcp_list` / `mcp_call` / `mcp_resource` tools.
//! Configuration follows the rpi convention: `XGRASS_MCP_CONFIG` (or
//! `RPI_MCP_CONFIG`), then `<workdir>/.rpi/mcp.json`, then the global
//! `~/.rpi/agent/mcp.json`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rpi_mcp_core::config::McpConfig;
use rpi_mcp_core::{ClientIdentity, Control, CoreRequestContext, McpRuntime, McpServerConfig};
use serde_json::{json, Value};

#[derive(Clone)]
pub struct McpManager {
    inner: Arc<Inner>,
}

struct Inner {
    runtime: McpRuntime,
    workdir: PathBuf,
    source_config_path: Option<PathBuf>,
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
            }),
        }
    }

    pub fn config_path(&self) -> Option<&Path> {
        self.inner.source_config_path.as_deref()
    }

    pub fn meta(&self) -> Value {
        let mut servers = Vec::new();
        if let Some(path) = self.config_path() {
            if let Some(normalized) = normalized_config_path(path) {
                if let Ok(text) = std::fs::read_to_string(normalized) {
                    if let Ok(config) = McpConfig::parse(&text) {
                        for (name, server) in &config.servers {
                            let (transport, enabled) = match server {
                                McpServerConfig::Stdio(value) => ("stdio", value.enabled),
                                McpServerConfig::Http(value) => ("http", value.enabled),
                            };
                            servers.push(json!({
                                "name": name,
                                "transport": transport,
                                "enabled": enabled,
                            }));
                        }
                    }
                }
            }
        }
        json!({
            "configPath": self.config_path().map(|p| p.to_string_lossy()),
            "servers": servers,
        })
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
                    "MCP config not found; create {}/.rpi/mcp.json or set XGRASS_MCP_CONFIG",
                    self.inner.workdir.display()
                )
            })?;
            let path = normalized_config_path(path)
                .ok_or_else(|| format!("MCP config not readable: {}", path.display()))?;
            params["configPath"] = json!(path.to_string_lossy());
        }
        Ok(params)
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

fn resolve_config_path(workdir: &Path) -> Option<PathBuf> {
    for key in ["XGRASS_MCP_CONFIG", "RPI_MCP_CONFIG"] {
        if let Some(value) = std::env::var_os(key).filter(|value| !value.is_empty()) {
            let path = PathBuf::from(value);
            return Some(if path.is_absolute() {
                path
            } else {
                workdir.join(path)
            });
        }
    }

    let project = workdir.join(".rpi/mcp.json");
    if project.is_file() {
        return Some(project);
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
}
