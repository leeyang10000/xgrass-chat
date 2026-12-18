//! Worker-facing Browser host MCP provider (`create/list/navigate/snapshot/
//! click/type/close/screenshot`). Every call is bound to one task and one
//! run generation, requires the class `browser` opt-in and the live
//! `browser_enabled` setting, and checks per-origin consent before reading
//! or interacting with a page.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use serde_json::{json, Value};
use xgrass_app::{AppKey, AppManager};
use xgrass_harness::llm::{AttachmentRef, ContentBlock, ToolSchema};
use xgrass_harness::tool::{DynamicTools, Tool, ToolContext, ToolOutcome};

use crate::browser_host::{
    browser_mcp_tool_names, ensure_origin_consent, origin_of, refresh_worker_tab,
    validate_navigation_url, worker_click_ref, worker_close, worker_create, worker_list,
    worker_navigate, worker_screenshot, worker_snapshot, worker_type_ref, BrowserHost, TabSnapshot,
};
use crate::settings::Settings;

pub(crate) struct BrowserMcpProvider {
    pub(crate) manager: Arc<AppManager>,
    pub(crate) app_key: AppKey,
    pub(crate) host: Arc<BrowserHost>,
    pub(crate) task_id: i64,
    pub(crate) task_name: String,
    pub(crate) server: String,
    pub(crate) settings: Arc<RwLock<Settings>>,
    pub(crate) authorized: bool,
    pub(crate) expected_generation: u64,
}

impl BrowserMcpProvider {
    pub(crate) fn tool_names(&self) -> Vec<String> {
        browser_mcp_tool_names(&self.server)
    }

    fn guard(&self, tool: &str) -> Result<(), ToolOutcome> {
        if !self.authorized {
            return Err(ToolOutcome::failure(
                tool,
                "BROWSER_NOT_AUTHORIZED",
                "This task's worker class did not opt into the browser capability.",
            ));
        }
        if !self
            .settings
            .read()
            .expect("settings lock")
            .browser_enabled()
        {
            return Err(ToolOutcome::failure(
                tool,
                "BROWSER_DISABLED",
                "Browser automation is disabled in Settings; do not retry until the user enables it.",
            ));
        }
        if self.host.app_generation() != self.expected_generation {
            return Err(ToolOutcome::failure(
                tool,
                "BROWSER_DISABLED",
                "The Browser app was stopped or restarted; this browser tool handle is no longer valid.",
            ));
        }
        Ok(())
    }
}

impl DynamicTools for BrowserMcpProvider {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        if self.guard("browser").is_err() {
            return Vec::new();
        }
        crate::browser_host::BROWSER_MCP_TOOLS
            .iter()
            .map(|action| {
                Arc::new(BrowserHookTool {
                    provider: Arc::new(ProviderHandle {
                        manager: self.manager.clone(),
                        app_key: self.app_key.clone(),
                        host: self.host.clone(),
                        task_id: self.task_id,
                        task_name: self.task_name.clone(),
                        server: self.server.clone(),
                        settings: self.settings.clone(),
                        authorized: self.authorized,
                        expected_generation: self.expected_generation,
                    }),
                    action,
                }) as Arc<dyn Tool>
            })
            .collect()
    }
}

/// Cloneable handle shared by provider tools (the provider itself is owned by
/// `AppRuntime` only for injection; each tool keeps the same checks).
#[derive(Clone)]
struct ProviderHandle {
    manager: Arc<AppManager>,
    app_key: AppKey,
    host: Arc<BrowserHost>,
    task_id: i64,
    task_name: String,
    server: String,
    settings: Arc<RwLock<Settings>>,
    authorized: bool,
    expected_generation: u64,
}

impl ProviderHandle {
    fn tool_name(&self, action: &str) -> String {
        format!("mcp__{}__{action}", self.server)
    }

    fn guard(&self, tool: &str) -> Result<(), ToolOutcome> {
        if !self.authorized {
            return Err(ToolOutcome::failure(
                tool,
                "BROWSER_NOT_AUTHORIZED",
                "This task's worker class did not opt into the browser capability.",
            ));
        }
        if !self
            .settings
            .read()
            .expect("settings lock")
            .browser_enabled()
        {
            return Err(ToolOutcome::failure(
                tool,
                "BROWSER_DISABLED",
                "Browser automation is disabled in Settings; do not retry until the user enables it.",
            ));
        }
        if self.host.app_generation() != self.expected_generation {
            return Err(ToolOutcome::failure(
                tool,
                "BROWSER_DISABLED",
                "The Browser app was stopped or restarted; this browser tool handle is no longer valid.",
            ));
        }
        Ok(())
    }

    fn focus_tab(&self, tab_id: &str) {
        let _ = self.manager.publish_focus(&self.app_key, "tab", tab_id);
    }
}

fn app_failure(tool: &str, error: xgrass_app::AppError) -> ToolOutcome {
    ToolOutcome::failure(tool, error.code, error.message)
}

async fn consented_tab(
    handle: &ProviderHandle,
    tool: &str,
    tab_id: &str,
    ctx: &ToolContext,
) -> Result<TabSnapshot, ToolOutcome> {
    let inner = handle.host.inner();
    for _ in 0..4 {
        let before = refresh_worker_tab(&handle.host, handle.task_id, tab_id)
            .await
            .map_err(|error| app_failure(tool, error))?;
        let before_origin = origin_of(&before.url);
        if let Some(origin) = &before_origin {
            ensure_origin_consent(
                &inner,
                handle.task_id,
                &handle.task_name,
                origin,
                ctx.cancel.as_ref(),
            )
            .await?;
        } else if before.url != "about:blank" {
            return Err(ToolOutcome::failure(
                tool,
                "INVALID_URL",
                "The current page has no allowed http(s) origin.",
            ));
        }
        // Re-verify after approval: the page may have navigated while the
        // user was deciding. Re-ask for any new origin before returning.
        let after = refresh_worker_tab(&handle.host, handle.task_id, tab_id)
            .await
            .map_err(|error| app_failure(tool, error))?;
        let after_origin = origin_of(&after.url);
        if after.session_id == before.session_id
            && after.doc_version == before.doc_version
            && after_origin == before_origin
            && (after_origin.is_some() || after.url == "about:blank")
        {
            return Ok(after);
        }
    }
    Err(ToolOutcome::failure(
        tool,
        "BROWSER_CHANGED",
        "The page kept changing while asking for approval; stop and report it.",
    ))
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub(crate) struct BrowserHookTool {
    provider: Arc<ProviderHandle>,
    action: &'static str,
}

impl BrowserHookTool {
    fn schema_for(&self) -> ToolSchema {
        let name = self.provider.tool_name(self.action);
        match self.action {
            "create" => ToolSchema::new(
                name,
                "Create a new Agent tab owned by this task (optional http(s) URL). Returns an opaque tabId; later calls must pass it explicitly.",
                json!({
                    "type": "object",
                    "properties": { "url": { "type": "string", "description": "Optional http(s) URL to open." } },
                    "additionalProperties": false
                }),
            ),
            "list" => ToolSchema::new(
                name,
                "List Agent tabs owned by this task only. User tabs and other tasks' tabs are never visible.",
                json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            ),
            "navigate" => ToolSchema::new(
                name,
                "Navigate one of this task's tabs to an explicit http(s) URL. Cross-origin navigation asks the user when consent policy is ask.",
                json!({
                    "type": "object",
                    "properties": {
                        "tabId": { "type": "string" },
                        "url": { "type": "string" }
                    },
                    "required": ["tabId", "url"],
                    "additionalProperties": false
                }),
            ),
            "snapshot" => ToolSchema::new(
                name,
                "Return accessible text and short-lived element refs for one of this task's tabs. Refs are bound to the tab/document and expire on navigation or the next snapshot.",
                json!({
                    "type": "object",
                    "properties": { "tabId": { "type": "string" } },
                    "required": ["tabId"],
                    "additionalProperties": false
                }),
            ),
            "click" => ToolSchema::new(
                name,
                "Click one element ref returned by the latest snapshot for this task's tab.",
                json!({
                    "type": "object",
                    "properties": {
                        "tabId": { "type": "string" },
                        "ref": { "type": "string" },
                        "document": { "type": "string", "description": "Optional document token from the snapshot." }
                    },
                    "required": ["tabId", "ref"],
                    "additionalProperties": false
                }),
            ),
            "type" => ToolSchema::new(
                name,
                "Focus one element ref and type text into it (optional Enter submit).",
                json!({
                    "type": "object",
                    "properties": {
                        "tabId": { "type": "string" },
                        "ref": { "type": "string" },
                        "text": { "type": "string" },
                        "submit": { "type": "boolean" },
                        "document": { "type": "string" }
                    },
                    "required": ["tabId", "ref", "text"],
                    "additionalProperties": false
                }),
            ),
            "close" => ToolSchema::new(
                name,
                "Close one of this task's Agent tabs.",
                json!({
                    "type": "object",
                    "properties": { "tabId": { "type": "string" } },
                    "required": ["tabId"],
                    "additionalProperties": false
                }),
            ),
            _ => ToolSchema::new(
                name,
                "Capture a PNG screenshot of this task's tab (size-limited; requires origin approval under ask policy).",
                json!({
                    "type": "object",
                    "properties": { "tabId": { "type": "string" } },
                    "required": ["tabId"],
                    "additionalProperties": false
                }),
            ),
        }
    }
}

#[async_trait]
impl Tool for BrowserHookTool {
    fn schema(&self) -> ToolSchema {
        self.schema_for()
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let name = self.provider.tool_name(self.action);
        if let Err(outcome) = self.provider.guard(&name) {
            return outcome;
        }
        match self.action {
            "list" => match worker_list(&self.provider.host, self.provider.task_id).await {
                Ok(value) => ToolOutcome::success(value.to_string()),
                Err(error) => app_failure(&name, error),
            },
            "create" => {
                let url = args
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|u| !u.is_empty());
                let url = match url {
                    Some(url) => match validate_navigation_url(url, None) {
                        Ok(url) => Some(url),
                        Err(error) => return app_failure(&name, error),
                    },
                    None => None,
                };
                if let Some(url) = &url {
                    if let Some(origin) = origin_of(url) {
                        let inner = self.provider.host.inner();
                        if let Err(outcome) = ensure_origin_consent(
                            &inner,
                            self.provider.task_id,
                            &self.provider.task_name,
                            &origin,
                            ctx.cancel.as_ref(),
                        )
                        .await
                        {
                            return outcome;
                        }
                    }
                }
                match worker_create(&self.provider.host, self.provider.task_id, url).await {
                    Ok(value) => {
                        if let Some(tab_id) = value.get("id").and_then(Value::as_str) {
                            self.provider.focus_tab(tab_id);
                        }
                        ToolOutcome::success(value.to_string())
                    }
                    Err(error) => app_failure(&name, error),
                }
            }
            "navigate" => {
                let Some(tab_id) = arg_str(&args, "tabId") else {
                    return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "tabId is required");
                };
                let Some(raw_url) = arg_str(&args, "url") else {
                    return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "url is required");
                };
                let url = match validate_navigation_url(raw_url, None) {
                    Ok(url) => url,
                    Err(error) => return app_failure(&name, error),
                };
                let Some(origin) = origin_of(&url) else {
                    return ToolOutcome::failure(
                        &name,
                        "INVALID_URL",
                        "Only http(s) URLs can be navigated.",
                    );
                };
                // Verify ownership before asking for consent so guessing
                // another task's tab id never triggers a prompt.
                if let Err(error) =
                    refresh_worker_tab(&self.provider.host, self.provider.task_id, tab_id).await
                {
                    return app_failure(&name, error);
                }
                let inner = self.provider.host.inner();
                if let Err(outcome) = ensure_origin_consent(
                    &inner,
                    self.provider.task_id,
                    &self.provider.task_name,
                    &origin,
                    ctx.cancel.as_ref(),
                )
                .await
                {
                    return outcome;
                }
                // After approval, make sure the tab still belongs to this task
                // before navigating it (it may have been closed meanwhile).
                match worker_navigate(&self.provider.host, self.provider.task_id, tab_id, &url)
                    .await
                {
                    Ok(value) => {
                        self.provider.focus_tab(tab_id);
                        ToolOutcome::success(value.to_string())
                    }
                    Err(error) => app_failure(&name, error),
                }
            }
            "close" => {
                let Some(tab_id) = arg_str(&args, "tabId") else {
                    return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "tabId is required");
                };
                match worker_close(&self.provider.host, self.provider.task_id, tab_id).await {
                    Ok(value) => ToolOutcome::success(value.to_string()),
                    Err(error) => app_failure(&name, error),
                }
            }
            "snapshot" => {
                let Some(tab_id) = arg_str(&args, "tabId") else {
                    return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "tabId is required");
                };
                if let Err(outcome) = consented_tab(&self.provider, &name, tab_id, ctx).await {
                    return outcome;
                }
                match worker_snapshot(&self.provider.host, self.provider.task_id, tab_id).await {
                    Ok(value) => ToolOutcome::success(value.to_string()),
                    Err(error) => app_failure(&name, error),
                }
            }
            "click" => {
                let Some(tab_id) = arg_str(&args, "tabId") else {
                    return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "tabId is required");
                };
                let Some(reference) = arg_str(&args, "ref") else {
                    return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "ref is required");
                };
                let document = arg_str(&args, "document");
                if let Err(outcome) = consented_tab(&self.provider, &name, tab_id, ctx).await {
                    return outcome;
                }
                match worker_click_ref(
                    &self.provider.host,
                    self.provider.task_id,
                    tab_id,
                    document,
                    reference,
                )
                .await
                {
                    Ok(value) => ToolOutcome::success(value.to_string()),
                    Err(error) => app_failure(&name, error),
                }
            }
            "type" => {
                let Some(tab_id) = arg_str(&args, "tabId") else {
                    return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "tabId is required");
                };
                let Some(reference) = arg_str(&args, "ref") else {
                    return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "ref is required");
                };
                let Some(text) = args.get("text").and_then(Value::as_str) else {
                    return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "text is required");
                };
                let document = arg_str(&args, "document");
                let submit = args.get("submit").and_then(Value::as_bool).unwrap_or(false);
                if let Err(outcome) = consented_tab(&self.provider, &name, tab_id, ctx).await {
                    return outcome;
                }
                match worker_type_ref(
                    &self.provider.host,
                    self.provider.task_id,
                    tab_id,
                    document,
                    reference,
                    text,
                    submit,
                )
                .await
                {
                    Ok(value) => ToolOutcome::success(value.to_string()),
                    Err(error) => app_failure(&name, error),
                }
            }
            "screenshot" => {
                let Some(tab_id) = arg_str(&args, "tabId") else {
                    return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "tabId is required");
                };
                if let Err(outcome) = consented_tab(&self.provider, &name, tab_id, ctx).await {
                    return outcome;
                }
                match worker_screenshot(&self.provider.host, self.provider.task_id, tab_id).await {
                    Ok(data) => {
                        let bytes = (data.len() as u64 * 3) / 4;
                        let attachment = AttachmentRef {
                            id: format!("browser-shot-{}", uuid::Uuid::new_v4().simple()),
                            media_type: Some("image/png".into()),
                            bytes: Some(bytes),
                            path: None,
                            width: None,
                            height: None,
                            data: Some(data),
                            extra: BTreeMap::new(),
                        };
                        ToolOutcome::blocks(vec![
                            ContentBlock::text("Browser screenshot captured."),
                            ContentBlock::Image {
                                attachment,
                                offloaded: None,
                            },
                        ])
                    }
                    Err(error) => app_failure(&name, error),
                }
            }
            _ => ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "unknown browser action"),
        }
    }
}

// Keep the provider struct layout explicit for `AppRuntime` construction.
impl BrowserMcpProvider {
    pub(crate) fn new(
        manager: Arc<AppManager>,
        app_key: AppKey,
        host: Arc<BrowserHost>,
        task_id: i64,
        task_name: String,
        server: String,
        settings: Arc<RwLock<Settings>>,
        authorized: bool,
    ) -> Self {
        let expected_generation = host.app_generation();
        Self {
            manager,
            app_key,
            host,
            task_id,
            task_name,
            server,
            settings,
            authorized,
            expected_generation,
        }
    }
}

// `BrowserMcpProvider::new` lives below for `AppRuntime` construction.
