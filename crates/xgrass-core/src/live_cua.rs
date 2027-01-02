//! Live CUA gate: a single exclusive lease shared with normal workers, bound
//! to the phone holder's Live grant, exposing only a restricted tool subset.
//! Media never crosses this module.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::cua::CuaRuntime;
use crate::mobile_control::{
    MobileActionRequest, MobileControlError, MobileControlProjection, ANDROID_BRIDGE_VERSION,
    OWNER_LIVE,
};

pub const LIVE_TOOL_NAMES: &[&str] = &[
    "observe",
    "click",
    "type_text",
    "scroll",
    "ask_user",
    "finish_review",
];

const MAX_SEEN_CALLS: usize = 256;
const MAX_TURN_CALLS: u32 = 12;
const MAX_TOTAL_CALLS: u32 = 120;
const REQUEST_TIMEOUT_MS: u64 = 12_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LiveCuaError {
    pub code: String,
    pub message: String,
}

impl LiveCuaError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn from_mobile(error: MobileControlError) -> Self {
        Self::new(error.code, error.message)
    }
}

pub(crate) struct LiveSession {
    pub task_id: i64,
    pub live_epoch: u64,
    pub grant_epoch: u64,
    pub target_package: String,
    pub turn_epoch: u64,
    pub turn_cancel: CancellationToken,
    pub turn_calls: u32,
    pub total_calls: u32,
    pub write_in_flight: Option<String>,
    pub finished: bool,
    pub seen_calls: HashMap<String, Result<Value, LiveCuaError>>,
    pub seen_order: VecDeque<String>,
}

impl LiveSession {
    fn new(task_id: i64, live_epoch: u64, grant_epoch: u64, target_package: String) -> Self {
        Self {
            task_id,
            live_epoch,
            grant_epoch,
            target_package,
            turn_epoch: 0,
            turn_cancel: CancellationToken::new(),
            turn_calls: 0,
            total_calls: 0,
            write_in_flight: None,
            finished: false,
            seen_calls: HashMap::new(),
            seen_order: VecDeque::new(),
        }
    }

    fn info(&self) -> Value {
        json!({
            "taskId": self.task_id,
            "liveEpoch": self.live_epoch,
            "grantEpoch": self.grant_epoch,
            "targetPackage": self.target_package,
            "owner": OWNER_LIVE,
            "turnEpoch": self.turn_epoch,
            "tools": LIVE_TOOL_NAMES,
        })
    }

    fn record(&mut self, call_id: &str, result: Result<Value, LiveCuaError>) {
        if self.seen_calls.contains_key(call_id) {
            return;
        }
        self.seen_calls.insert(call_id.to_string(), result);
        self.seen_order.push_back(call_id.to_string());
        while self.seen_order.len() > MAX_SEEN_CALLS {
            if let Some(old) = self.seen_order.pop_front() {
                self.seen_calls.remove(&old);
            }
        }
    }

    fn release_write(&mut self, call_id: &str) {
        if self.write_in_flight.as_deref() == Some(call_id) {
            self.write_in_flight = None;
        }
    }
}

struct PreparedCall {
    tool: &'static str,
    mobile_op: Option<&'static str>,
    mobile_args: Value,
    is_write: bool,
}

fn is_valid_short_ref(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-' | '.'))
}

fn is_valid_call_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && is_valid_short_ref(value)
}

fn eligible_package(package: &str) -> bool {
    let pkg = package.trim();
    pkg == crate::mobile_control::ALL_PACKAGES_TOKEN
        || crate::mobile_control::eligible_mobile_package(pkg)
}

fn live_target_allowed(projection: &MobileControlProjection, target_package: &str) -> bool {
    let pkg = target_package.trim();
    if pkg == crate::mobile_control::ALL_PACKAGES_TOKEN {
        projection.allows_all_eligible()
    } else {
        projection.allows_package(pkg)
    }
}

fn forbidden_live_arg(key: &str) -> bool {
    matches!(
        key,
        "package"
            | "package_name"
            | "packageName"
            | "coordinate"
            | "x"
            | "y"
            | "bounds"
            | "route"
            | "surface_epoch"
            | "surfaceEpoch"
            | "grant_id"
            | "grantId"
            | "owner"
            | "backend"
            | "backend_epoch"
            | "backendEpoch"
            | "task_id"
            | "taskId"
            | "request_id"
            | "requestId"
            | "include_screenshot"
            | "includeScreenshot"
            | "command"
            | "shell"
            | "intent"
            | "uri"
            | "clipboard"
            | "host"
    )
}

fn normalize_tool_name(tool: &str) -> &str {
    tool.trim()
        .strip_prefix("mcp__cua-driver__")
        .unwrap_or(tool.trim())
}

fn prepare_call(tool: &str, args: &Value) -> Result<PreparedCall, LiveCuaError> {
    let name = normalize_tool_name(tool);
    if !LIVE_TOOL_NAMES.contains(&name) {
        return Err(LiveCuaError::new(
            "TOOL_NOT_ALLOWED",
            "该工具不在实时协助白名单内",
        ));
    }
    let object = args
        .as_object()
        .ok_or_else(|| LiveCuaError::new("INVALID_TOOL_ARGUMENTS", "工具参数必须是 JSON 对象"))?;
    if let Some(key) = object.keys().find(|key| forbidden_live_arg(key)) {
        return Err(LiveCuaError::new(
            "INVALID_TOOL_ARGUMENTS",
            format!("实时协助不接受参数 {key}"),
        ));
    }
    let allowed: &[&str] = match name {
        "observe" | "ask_user" | "finish_review" => match name {
            "ask_user" => &["question"],
            "finish_review" => &["summary"],
            _ => &[],
        },
        "click" => &["element_token"],
        "type_text" => &["element_token", "text"],
        "scroll" => &["element_token", "direction"],
        _ => &[],
    };
    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(LiveCuaError::new(
            "INVALID_TOOL_ARGUMENTS",
            format!("不支持的参数 {key}"),
        ));
    }
    let required_string = |key: &str| -> Result<String, LiveCuaError> {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| {
                LiveCuaError::new("INVALID_TOOL_ARGUMENTS", format!("缺少字符串参数 {key}"))
            })
    };
    let required_token = |key: &str| -> Result<String, LiveCuaError> {
        let token = required_string(key)?;
        if !is_valid_short_ref(&token) {
            return Err(LiveCuaError::new(
                "INVALID_TOOL_ARGUMENTS",
                "element_token 无效",
            ));
        }
        Ok(token)
    };
    match name {
        "observe" => Ok(PreparedCall {
            tool: "observe",
            mobile_op: Some("get_window_state"),
            // Screenshot upload is never exposed through the Live tool.
            mobile_args: json!({}),
            is_write: false,
        }),
        "click" => {
            let token = required_token("element_token")?;
            Ok(PreparedCall {
                tool: "click",
                mobile_op: Some("click"),
                mobile_args: json!({ "element_token": token }),
                is_write: true,
            })
        }
        "type_text" => {
            let token = required_token("element_token")?;
            let text = required_string("text")?;
            if text.len() > 20_000 {
                return Err(LiveCuaError::new("INVALID_TOOL_ARGUMENTS", "输入内容过长"));
            }
            Ok(PreparedCall {
                tool: "type_text",
                mobile_op: Some("type_text"),
                mobile_args: json!({ "element_token": token, "text": text }),
                is_write: true,
            })
        }
        "scroll" => {
            let direction = required_string("direction")?;
            if !matches!(direction.as_str(), "up" | "down" | "left" | "right") {
                return Err(LiveCuaError::new("INVALID_TOOL_ARGUMENTS", "滚动方向无效"));
            }
            let mut args = serde_json::Map::new();
            args.insert("direction".into(), json!(direction));
            if let Some(token) = object.get("element_token").and_then(Value::as_str) {
                if !is_valid_short_ref(token) {
                    return Err(LiveCuaError::new(
                        "INVALID_TOOL_ARGUMENTS",
                        "element_token 无效",
                    ));
                }
                args.insert("element_token".into(), json!(token));
            }
            Ok(PreparedCall {
                tool: "scroll",
                mobile_op: Some("scroll"),
                mobile_args: Value::Object(args),
                is_write: true,
            })
        }
        "ask_user" => {
            let question = required_string("question")?;
            if question.trim().is_empty() || question.chars().count() > 2_000 {
                return Err(LiveCuaError::new("INVALID_TOOL_ARGUMENTS", "问题内容无效"));
            }
            Ok(PreparedCall {
                tool: "ask_user",
                mobile_op: None,
                mobile_args: json!({ "question": question }),
                is_write: false,
            })
        }
        "finish_review" => {
            let summary = required_string("summary")?;
            if summary.chars().count() > 4_000 {
                return Err(LiveCuaError::new("INVALID_TOOL_ARGUMENTS", "摘要过长"));
            }
            Ok(PreparedCall {
                tool: "finish_review",
                mobile_op: None,
                mobile_args: json!({ "summary": summary }),
                is_write: false,
            })
        }
        _ => Err(LiveCuaError::new(
            "TOOL_NOT_ALLOWED",
            "该工具不在实时协助白名单内",
        )),
    }
}

fn capability_allowed(projection: &MobileControlProjection, tool: &str) -> bool {
    let caps = projection.effective_capabilities();
    match tool {
        "observe" | "ask_user" | "finish_review" => true,
        "click" => caps.click,
        "type_text" => caps.type_text,
        "scroll" => caps.scroll,
        _ => false,
    }
}

fn validate_live_projection(
    projection: &MobileControlProjection,
    grant_epoch: u64,
    target_package: &str,
    tool: &str,
) -> Result<(), LiveCuaError> {
    if let Some(code) = projection.unavailable_code() {
        return Err(LiveCuaError::new(code, projection.unavailable_message()));
    }
    if projection.effective_owner() != OWNER_LIVE {
        return Err(LiveCuaError::new(
            "OWNER_MISMATCH",
            "手机授权不属于实时协助会话",
        ));
    }
    if projection.grant_epoch != grant_epoch {
        return Err(LiveCuaError::new(
            "CONTROL_EXPIRED",
            "手机授权已变更，实时会话不能继续",
        ));
    }
    if !live_target_allowed(projection, target_package) {
        return Err(LiveCuaError::new(
            "APP_NOT_ALLOWED",
            "目标应用不在本次授权范围内",
        ));
    }
    if !capability_allowed(projection, tool) {
        return Err(LiveCuaError::new(
            "BACKEND_UNAVAILABLE",
            "所选控制后端不支持该实时动作",
        ));
    }
    Ok(())
}

impl CuaRuntime {
    /// Begin one Live session: allocate a non-conflicting positive task id,
    /// atomically take the same exclusive CUA lease normal workers use, and
    /// bind the phone holder's current Live grant. Never preempts a worker.
    pub async fn begin_live(
        self: &std::sync::Arc<Self>,
        live_epoch: u64,
        target_package: &str,
    ) -> Result<Value, LiveCuaError> {
        if live_epoch == 0 {
            return Err(LiveCuaError::new(
                "INVALID_ARGUMENTS",
                "liveEpoch 必须为正整数",
            ));
        }
        let package = target_package.trim();
        if !eligible_package(package) {
            return Err(LiveCuaError::new(
                "APP_NOT_ALLOWED",
                "目标应用不可用于实时协助",
            ));
        }
        let Some(mobile) = self.mobile.clone() else {
            return Err(LiveCuaError::new(
                "CONTROL_NOT_GRANTED",
                "Phone control is not available on this node.",
            ));
        };
        let projection = mobile.projection();
        if let Some(code) = projection.unavailable_code() {
            return Err(LiveCuaError::new(code, projection.unavailable_message()));
        }
        if projection.effective_owner() != OWNER_LIVE {
            return Err(LiveCuaError::new(
                "OWNER_MISMATCH",
                "手机持有人尚未授权实时协助会话",
            ));
        }
        if !live_target_allowed(&projection, package) {
            return Err(LiveCuaError::new(
                "APP_NOT_ALLOWED",
                "目标应用不在本次授权范围内",
            ));
        }

        let mut guard = self
            .live_session
            .lock()
            .map_err(|_| LiveCuaError::new("CONTROL_BUSY", "live state lock poisoned"))?;
        if let Some(existing) = guard.as_ref() {
            if existing.live_epoch == live_epoch {
                return Ok(existing.info());
            }
            return Err(LiveCuaError::new(
                "CONTROL_BUSY",
                "Another Live session is already active.",
            ));
        }
        // Allocate a positive id that collides with neither the current lease
        // holder nor worker task metadata.
        let task_id = loop {
            let candidate = self.next_live_task_id.fetch_add(1, Ordering::SeqCst);
            let candidate = candidate.max(1);
            let lease_collision = self
                .shared
                .lease_holder()
                .is_some_and(|(held, _)| held == candidate);
            let meta_collision = self
                .task_meta
                .lock()
                .map(|meta| meta.contains_key(&candidate))
                .unwrap_or(false);
            if !lease_collision && !meta_collision {
                break candidate;
            }
        };
        self.shared
            .try_acquire_live_lease(task_id, "live")
            .map_err(|message| {
                let (code, rest) = message
                    .split_once(':')
                    .map(|(code, rest)| (code.trim(), rest.trim()))
                    .unwrap_or(("CONTROL_BUSY", message.as_str()));
                LiveCuaError::new(code, rest)
            })?;
        if !self
            .shared
            .bind_mobile_grant(task_id, projection.grant_epoch)
        {
            self.shared.release_lease(task_id);
            return Err(LiveCuaError::new(
                "CONTROL_EXPIRED",
                "The mobile grant changed while starting the Live session.",
            ));
        }
        let session = LiveSession::new(
            task_id,
            live_epoch,
            projection.grant_epoch,
            package.to_string(),
        );
        let info = session.info();
        *guard = Some(session);
        Ok(info)
    }

    /// Invoke one restricted Live tool call. Duplicate call ids within the
    /// connection epoch replay the first result; at most one write may be in
    /// flight; cancelled/old turns and revoked grants discard late results.
    pub async fn invoke_live(
        self: &std::sync::Arc<Self>,
        live_epoch: u64,
        turn_epoch: u64,
        call_id: &str,
        tool: &str,
        args: Value,
    ) -> Result<Value, LiveCuaError> {
        if !is_valid_call_id(call_id) {
            return Err(LiveCuaError::new("INVALID_ARGUMENTS", "callId 无效"));
        }
        let prepared = prepare_call(tool, &args)?;
        let Some(mobile) = self.mobile.clone() else {
            return Err(LiveCuaError::new(
                "CONTROL_NOT_GRANTED",
                "Phone control is not available on this node.",
            ));
        };

        // Reserve the call under the state lock without holding it across I/O.
        let (task_id, grant_epoch, target_package, cancel_token) = {
            let mut guard = self
                .live_session
                .lock()
                .map_err(|_| LiveCuaError::new("CONTROL_BUSY", "live state lock poisoned"))?;
            let session = guard.as_mut().ok_or_else(|| {
                LiveCuaError::new("CONTROL_NOT_GRANTED", "No active Live session.")
            })?;
            if session.live_epoch != live_epoch {
                return Err(LiveCuaError::new(
                    "CONTROL_EXPIRED",
                    "Live session epoch does not match.",
                ));
            }
            if let Some(cached) = session.seen_calls.get(call_id) {
                return cached.clone();
            }
            if session.turn_epoch != turn_epoch || session.turn_cancel.is_cancelled() {
                return Err(LiveCuaError::new(
                    "STALE_TURN",
                    "该调用属于已取消的旧回合，不会执行",
                ));
            }
            if session.finished && prepared.is_write {
                return Err(LiveCuaError::new(
                    "REVIEW_FINISHED",
                    "已进入人工提交交接，写入已锁定",
                ));
            }
            if session.turn_calls >= MAX_TURN_CALLS {
                return Err(LiveCuaError::new(
                    "CALL_BUDGET_EXCEEDED",
                    "本轮动作次数已达上限",
                ));
            }
            if session.total_calls >= MAX_TOTAL_CALLS {
                return Err(LiveCuaError::new(
                    "CALL_BUDGET_EXCEEDED",
                    "整场动作次数已达上限",
                ));
            }
            if prepared.is_write && session.write_in_flight.is_some() {
                return Err(LiveCuaError::new(
                    "CONTROL_BUSY",
                    "已有写入请求在途，请等待复核",
                ));
            }
            session.turn_calls += 1;
            session.total_calls += 1;
            if prepared.is_write {
                session.write_in_flight = Some(call_id.to_string());
            }
            (
                session.task_id,
                session.grant_epoch,
                session.target_package.clone(),
                session.turn_cancel.clone(),
            )
        };

        let mut finalize = |result: Result<Value, LiveCuaError>| -> Result<Value, LiveCuaError> {
            let outcome = {
                let mut guard = match self.live_session.lock() {
                    Ok(guard) => guard,
                    Err(_) => {
                        return Err(LiveCuaError::new(
                            "CONTROL_BUSY",
                            "live state lock poisoned",
                        ))
                    }
                };
                match guard.as_mut() {
                    Some(session) if session.live_epoch == live_epoch => {
                        session.release_write(call_id);
                        let stale = session.turn_epoch != turn_epoch || cancel_token.is_cancelled();
                        let final_result = if stale {
                            Err(LiveCuaError::new(
                                "STALE_TURN",
                                "回合已取消，晚到结果已丢弃",
                            ))
                        } else {
                            result
                        };
                        session.record(call_id, final_result.clone());
                        final_result
                    }
                    _ => Err(LiveCuaError::new(
                        "CONTROL_EXPIRED",
                        "实时会话已结束，结果已丢弃",
                    )),
                }
            };
            outcome
        };

        // Projection checks happen before any system action and before
        // reserving a no-op answer/review result.
        let projection = mobile.projection();
        if let Err(error) =
            validate_live_projection(&projection, grant_epoch, &target_package, prepared.tool)
        {
            return finalize(Err(error));
        }

        let Some(mobile_op) = prepared.mobile_op else {
            // ask_user / finish_review never touch the system.
            let current = {
                let mut guard = match self.live_session.lock() {
                    Ok(guard) => guard,
                    Err(_) => {
                        return Err(LiveCuaError::new(
                            "CONTROL_BUSY",
                            "live state lock poisoned",
                        ))
                    }
                };
                match guard.as_mut() {
                    Some(session) if session.live_epoch == live_epoch => {
                        if session.turn_epoch != turn_epoch || session.turn_cancel.is_cancelled() {
                            Some(Err(LiveCuaError::new("STALE_TURN", "回合已取消")))
                        } else {
                            if prepared.tool == "finish_review" {
                                session.finished = true;
                            }
                            let success = if prepared.tool == "ask_user" {
                                json!({
                                    "status": "waiting_for_user",
                                    "question": prepared.mobile_args["question"],
                                })
                            } else {
                                json!({
                                    "status": "review_finished",
                                    "writesLocked": true,
                                    "summary": prepared.mobile_args["summary"],
                                })
                            };
                            Some(Ok(success))
                        }
                    }
                    _ => Some(Err(LiveCuaError::new("CONTROL_EXPIRED", "实时会话已结束"))),
                }
            };
            return match current {
                Some(Ok(success)) => finalize(Ok(success)),
                Some(Err(error)) => finalize(Err(error)),
                None => finalize(Err(LiveCuaError::new("CONTROL_EXPIRED", "实时会话已结束"))),
            };
        };

        // Last turn/live check immediately before dispatching a system action.
        {
            let guard = match self.live_session.lock() {
                Ok(guard) => guard,
                Err(_) => {
                    return Err(LiveCuaError::new(
                        "CONTROL_BUSY",
                        "live state lock poisoned",
                    ))
                }
            };
            let Some(session) = guard.as_ref() else {
                return finalize(Err(LiveCuaError::new("CONTROL_EXPIRED", "实时会话已结束")));
            };
            if session.live_epoch != live_epoch {
                return finalize(Err(LiveCuaError::new("CONTROL_EXPIRED", "实时会话已结束")));
            }
            if session.turn_epoch != turn_epoch || session.turn_cancel.is_cancelled() {
                return finalize(Err(LiveCuaError::new(
                    "STALE_TURN",
                    "回合已取消，旧动作不会派发",
                )));
            }
        }

        let request = MobileActionRequest {
            version: ANDROID_BRIDGE_VERSION,
            host_epoch: projection.host_epoch.clone(),
            grant_epoch,
            task_id,
            request_id: uuid::Uuid::new_v4().to_string(),
            op: mobile_op.to_string(),
            args: prepared.mobile_args.clone(),
            timeout_ms: REQUEST_TIMEOUT_MS,
            route: projection.effective_route().to_string(),
            surface_epoch: projection.surface_epoch,
            backend: projection.effective_backend().to_string(),
            backend_epoch: projection.backend_epoch,
            owner: OWNER_LIVE.to_string(),
        };
        let response = self
            .mobile_request(request, Some(cancel_token.clone()), REQUEST_TIMEOUT_MS)
            .await;
        let result: Result<Value, LiveCuaError> = match response {
            Ok(response) => {
                if !response.result.ok {
                    Err(LiveCuaError::new(
                        response.result.code.unwrap_or_else(|| "TOOL_ERROR".into()),
                        response
                            .result
                            .message
                            .unwrap_or_else(|| "phone control action failed".into()),
                    ))
                } else {
                    Ok(response.result.data.unwrap_or_else(|| json!({})))
                }
            }
            Err(error) => Err(LiveCuaError::from_mobile(error)),
        };
        // A revoked/paused/rebound projection discards even a successful late
        // result; the system may have accepted the action but the model must not
        // see it as usable.
        let final_projection = mobile.projection();
        let result = if let Some(code) = final_projection.unavailable_code() {
            Err(LiveCuaError::new(
                code,
                final_projection.unavailable_message(),
            ))
        } else if final_projection.effective_owner() != OWNER_LIVE
            || final_projection.grant_epoch != grant_epoch
        {
            Err(LiveCuaError::new(
                "CONTROL_EXPIRED",
                "手机授权已变更，晚到结果已丢弃",
            ))
        } else {
            result
        };
        finalize(result)
    }

    /// Cancel the current turn without waiting for network/queue: advance the
    /// turn epoch, cancel the in-flight request token and clear the write slot.
    pub fn cancel_live_turn(&self, live_epoch: u64, reason: &str) -> Result<Value, LiveCuaError> {
        let mut guard = self
            .live_session
            .lock()
            .map_err(|_| LiveCuaError::new("CONTROL_BUSY", "live state lock poisoned"))?;
        let Some(session) = guard.as_mut() else {
            return Ok(json!({ "cancelled": false, "liveEpoch": live_epoch }));
        };
        if session.live_epoch != live_epoch {
            return Ok(json!({ "cancelled": false, "liveEpoch": live_epoch }));
        }
        let previous = session.turn_epoch;
        session.turn_epoch += 1;
        let old = std::mem::replace(&mut session.turn_cancel, CancellationToken::new());
        old.cancel();
        session.write_in_flight = None;
        session.turn_calls = 0;
        Ok(json!({
            "cancelled": true,
            "liveEpoch": live_epoch,
            "previousTurnEpoch": previous,
            "turnEpoch": session.turn_epoch,
            "reason": reason,
        }))
    }

    /// End the Live session and release only the lease/task owned by it.
    pub fn end_live(&self, live_epoch: u64) -> Result<Value, LiveCuaError> {
        let taken = {
            let mut guard = self
                .live_session
                .lock()
                .map_err(|_| LiveCuaError::new("CONTROL_BUSY", "live state lock poisoned"))?;
            match guard.as_ref() {
                Some(session) if session.live_epoch == live_epoch => guard.take(),
                _ => None,
            }
        };
        let Some(session) = taken else {
            return Ok(json!({ "ended": false, "liveEpoch": live_epoch }));
        };
        session.turn_cancel.cancel();
        if let Some(mobile) = &self.mobile {
            let projection = mobile.projection();
            mobile.release_task(&projection.host_epoch, session.grant_epoch, session.task_id);
        }
        self.shared.revoke_task(session.task_id);
        Ok(json!({
            "ended": true,
            "liveEpoch": live_epoch,
            "taskId": session.task_id,
        }))
    }

    /// Stop an active Live session during node shutdown/global revoke.
    pub(crate) fn clear_live_session(&self) {
        let taken = self
            .live_session
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(session) = taken {
            session.turn_cancel.cancel();
            self.shared.release_lease(session.task_id);
        }
    }

    pub fn live_session_info(&self) -> Option<Value> {
        self.live_session
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(LiveSession::info))
    }
}
