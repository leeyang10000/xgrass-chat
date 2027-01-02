//! Android JNI surface for `com.xgrass.chat.node.NativeHostBridge`.
//! Only compiled for Android targets; desktop tests exercise the bridge core.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jint, jstring, JNI_FALSE, JNI_TRUE};
use jni::{JNIEnv, JavaVM};
use serde_json::json;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use xgrass_core::mobile_control::{
    MobileActionRequest, MobileActionResponse, MobileActionResult, MobileControlBackend,
    MobileControlError, MobileControlProjection, MobileImage,
};

use crate::{
    parse_address_csv, BridgeError, EmbeddedHostManager, StartConfig, StartResponse,
    BRIDGE_ABI_VERSION,
};

static MANAGER: OnceLock<EmbeddedHostManager> = OnceLock::new();
static BACKEND: OnceLock<Mutex<Option<Arc<JniControlBackend>>>> = OnceLock::new();

fn manager() -> Result<&'static EmbeddedHostManager, String> {
    if let Some(manager) = MANAGER.get() {
        return Ok(manager);
    }
    let created = EmbeddedHostManager::new()?;
    let _ = MANAGER.set(created);
    MANAGER
        .get()
        .ok_or_else(|| "embedded host manager unavailable".to_string())
}

fn backend_slot() -> &'static Mutex<Option<Arc<JniControlBackend>>> {
    BACKEND.get_or_init(|| Mutex::new(None))
}

fn set_backend(backend: Option<Arc<JniControlBackend>>) {
    if let Ok(mut slot) = backend_slot().lock() {
        *slot = backend;
    }
}

fn current_backend() -> Option<Arc<JniControlBackend>> {
    backend_slot().lock().ok().and_then(|slot| slot.clone())
}

type PendingMap =
    HashMap<String, oneshot::Sender<Result<MobileActionResponse, MobileControlError>>>;

pub struct JniControlBackend {
    vm: JavaVM,
    callbacks: GlobalRef,
    host_epoch: Mutex<String>,
    projection: Mutex<MobileControlProjection>,
    pending: Mutex<PendingMap>,
}

impl JniControlBackend {
    fn new(vm: JavaVM, callbacks: GlobalRef) -> Self {
        Self {
            vm,
            callbacks,
            host_epoch: Mutex::new(String::new()),
            projection: Mutex::new(MobileControlProjection {
                state: "Off".into(),
                host_epoch: String::new(),
                ..Default::default()
            }),
            pending: Mutex::new(HashMap::new()),
        }
    }

    fn set_projection(&self, projection: MobileControlProjection) {
        if let Ok(mut slot) = self.projection.lock() {
            *slot = projection;
        }
    }

    fn notify_no_args(&self, method: &str, signature: &str, host: &str) -> Result<(), String> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| format!("attach JNI thread: {error}"))?;
        let host = env
            .new_string(host)
            .map_err(|error| format!("JNI string: {error}"))?;
        let result = env.call_method(
            self.callbacks.as_obj(),
            method,
            signature,
            &[JValue::Object(&host)],
        );
        if result.is_err() {
            let _ = env.exception_clear();
        }
        result
            .map(|_| ())
            .map_err(|error| format!("JNI {method}: {error}"))
    }

    fn notify_cancel(&self, host_epoch: &str, request_id: &str) -> Result<(), String> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| format!("attach JNI thread: {error}"))?;
        let host = env
            .new_string(host_epoch)
            .map_err(|error| format!("JNI string: {error}"))?;
        let request = env
            .new_string(request_id)
            .map_err(|error| format!("JNI string: {error}"))?;
        let result = env.call_method(
            self.callbacks.as_obj(),
            "onControlCancel",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(&host), JValue::Object(&request)],
        );
        if result.is_err() {
            let _ = env.exception_clear();
        }
        result
            .map(|_| ())
            .map_err(|error| format!("JNI onControlCancel: {error}"))
    }

    fn notify_release(
        &self,
        host_epoch: &str,
        grant_epoch: u64,
        task_id: i64,
    ) -> Result<(), String> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| format!("attach JNI thread: {error}"))?;
        let host = env
            .new_string(host_epoch)
            .map_err(|error| format!("JNI string: {error}"))?;
        let result = env.call_method(
            self.callbacks.as_obj(),
            "onReleaseTask",
            "(Ljava/lang/String;JJ)V",
            &[
                JValue::Object(&host),
                JValue::Long(grant_epoch as i64),
                JValue::Long(task_id),
            ],
        );
        if result.is_err() {
            let _ = env.exception_clear();
        }
        result
            .map(|_| ())
            .map_err(|error| format!("JNI onReleaseTask: {error}"))
    }

    fn dispatch(&self, request: &MobileActionRequest) -> Result<(), String> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| format!("attach JNI thread: {error}"))?;
        let host = env
            .new_string(&request.host_epoch)
            .map_err(|error| format!("JNI string: {error}"))?;
        let request_id = env
            .new_string(&request.request_id)
            .map_err(|error| format!("JNI string: {error}"))?;
        let payload = serde_json::to_string(request)
            .map_err(|error| format!("serialize action request: {error}"))?;
        let json = env
            .new_string(payload)
            .map_err(|error| format!("JNI string: {error}"))?;
        let result = env.call_method(
            self.callbacks.as_obj(),
            "onControlRequest",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            &[
                JValue::Object(&host),
                JValue::Object(&request_id),
                JValue::Object(&json),
            ],
        );
        if result.is_err() {
            let _ = env.exception_clear();
        }
        result
            .map(|_| ())
            .map_err(|error| format!("JNI onControlRequest: {error}"))
    }

    fn complete(
        &self,
        request_id: &str,
        outcome: Result<MobileActionResponse, MobileControlError>,
    ) {
        let sender = self
            .pending
            .lock()
            .ok()
            .and_then(|mut pending| pending.remove(request_id));
        if let Some(sender) = sender {
            let _ = sender.send(outcome);
        }
    }

    fn fail_all(&self, code: &str, message: &str) {
        let drained = self
            .pending
            .lock()
            .ok()
            .map(|mut pending| pending.drain().map(|(_, tx)| tx).collect::<Vec<_>>())
            .unwrap_or_default();
        for sender in drained {
            let _ = sender.send(Err(MobileControlError::new(code, message)));
        }
    }
}

#[async_trait]
impl MobileControlBackend for JniControlBackend {
    fn projection(&self) -> MobileControlProjection {
        self.projection
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_default()
    }

    async fn request(
        &self,
        request: MobileActionRequest,
        cancel: Option<CancellationToken>,
    ) -> Result<MobileActionResponse, MobileControlError> {
        struct PendingGuard<'a> {
            backend: &'a JniControlBackend,
            request_id: String,
            armed: bool,
        }
        impl Drop for PendingGuard<'_> {
            fn drop(&mut self) {
                if !self.armed {
                    return;
                }
                if let Ok(mut pending) = self.backend.pending.lock() {
                    pending.remove(&self.request_id);
                }
                let host_epoch = self
                    .backend
                    .host_epoch
                    .lock()
                    .map(|value| value.clone())
                    .unwrap_or_default();
                let _ = self.backend.notify_cancel(&host_epoch, &self.request_id);
            }
        }

        let request_id = request.request_id.clone();
        let host_epoch = request.host_epoch.clone();
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self
                .pending
                .lock()
                .map_err(|_| MobileControlError::new("CONTROL_BUSY", "pending lock poisoned"))?;
            pending.insert(request_id.clone(), tx);
        }
        let mut guard = PendingGuard {
            backend: self,
            request_id: request_id.clone(),
            armed: true,
        };
        if let Err(error) = self.dispatch(&request) {
            guard.armed = false;
            if let Ok(mut pending) = self.pending.lock() {
                pending.remove(&request_id);
            }
            self.complete(
                &request_id,
                Err(MobileControlError::new("CONTROL_BUSY", error)),
            );
        }
        let cancelled = async {
            match &cancel {
                Some(token) => token.cancelled().await,
                None => std::future::pending::<()>().await,
            }
        };
        let _ = &host_epoch;
        tokio::select! {
            result = rx => {
                guard.armed = false;
                if let Ok(mut pending) = self.pending.lock() {
                    pending.remove(&request_id);
                }
                match result {
                    Ok(outcome) => outcome,
                    Err(_) => Err(MobileControlError::new("CANCELLED", "phone action channel closed")),
                }
            }
            _ = cancelled => {
                // Leaving `guard` armed removes the pending entry and tells
                // Kotlin to settle this requestId as cancelled exactly once.
                Err(MobileControlError::new("CANCELLED", "task cancelled before the phone answered"))
            }
        }
    }

    fn release_task(&self, host_epoch: &str, grant_epoch: u64, task_id: i64) {
        let _ = self.notify_release(host_epoch, grant_epoch, task_id);
    }

    fn cancel_request(&self, host_epoch: &str, request_id: &str) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(request_id);
        }
        let _ = self.notify_cancel(host_epoch, request_id);
    }

    fn revoke(&self) {
        if let Ok(mut projection) = self.projection.lock() {
            projection.state = "Expired".into();
            projection.reason = Some("control was revoked remotely".into());
        }
        self.fail_all("CONTROL_EXPIRED", "control was revoked");
        let epoch = self
            .host_epoch
            .lock()
            .map(|value| value.clone())
            .unwrap_or_default();
        let _ = self.notify_no_args("onControlRevoked", "(Ljava/lang/String;)V", &epoch);
    }

    fn shutdown(&self) {
        self.fail_all("CANCELLED", "node stopped");
        if let Ok(mut projection) = self.projection.lock() {
            projection.state = "Off".into();
        }
    }
}

fn parse_manage_start(config: &str) -> Result<StartConfig, String> {
    serde_json::from_str::<StartConfig>(config)
        .map_err(|error| format!("invalid start config: {error}"))
}

fn return_json(env: &mut JNIEnv, value: serde_json::Value) -> jstring {
    let text = value.to_string();
    env.new_string(text)
        .map(|value| value.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_xgrass_chat_node_NativeHostBridge_nativeVersion(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    BRIDGE_ABI_VERSION as jint
}

#[no_mangle]
pub extern "system" fn Java_com_xgrass_chat_node_NativeHostBridge_nativeStart(
    mut env: JNIEnv,
    _class: JClass,
    config: JString,
    callbacks: JObject,
) -> jstring {
    let config_text: String = match env.get_string(&config) {
        Ok(value) => value.into(),
        Err(error) => {
            return return_json(
                &mut env,
                json!(BridgeError::from(format!("read config string: {error}"))),
            )
        }
    };
    let config = match parse_manage_start(&config_text) {
        Ok(config) => config,
        Err(error) => return return_json(&mut env, json!(BridgeError::from(error))),
    };
    let vm = match env.get_java_vm() {
        Ok(vm) => vm,
        Err(error) => {
            return return_json(
                &mut env,
                json!(BridgeError::from(format!("get JavaVM: {error}"))),
            )
        }
    };
    let callbacks = match env.new_global_ref(&callbacks) {
        Ok(callbacks) => callbacks,
        Err(error) => {
            return return_json(
                &mut env,
                json!(BridgeError::from(format!(
                    "create callback global ref: {error}"
                ))),
            )
        }
    };
    let backend = Arc::new(JniControlBackend::new(vm, callbacks));
    set_backend(Some(backend.clone()));
    xgrass_core::mobile_control::register_mobile_backend(backend.clone());
    let manager = match manager() {
        Ok(manager) => manager,
        Err(error) => {
            set_backend(None);
            return return_json(&mut env, json!(BridgeError::from(error)));
        }
    };
    match manager.start(config) {
        Ok((ready, epoch)) => {
            if let Ok(mut slot) = backend.host_epoch.lock() {
                *slot = epoch;
            }
            let response = serde_json::to_value(StartResponse { ok: true, ready }).unwrap();
            return_json(&mut env, response)
        }
        Err(error) => {
            xgrass_core::mobile_control::clear_mobile_backend();
            set_backend(None);
            return_json(&mut env, json!(BridgeError::from(error)))
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_xgrass_chat_node_NativeHostBridge_nativeStop(
    _env: JNIEnv,
    _class: JClass,
    host_epoch: JString,
) -> jboolean {
    let mut env = _env;
    let epoch: String = match env.get_string(&host_epoch) {
        Ok(value) => value.into(),
        Err(_) => return JNI_FALSE,
    };
    let stopped = match manager() {
        Ok(manager) => manager.stop(&epoch),
        Err(_) => false,
    };
    if stopped {
        if let Some(backend) = current_backend() {
            backend.shutdown();
        }
        set_backend(None);
        xgrass_core::mobile_control::clear_mobile_backend();
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_com_xgrass_chat_node_NativeHostBridge_nativeUpdateLan(
    mut env: JNIEnv,
    _class: JClass,
    host_epoch: JString,
    addresses_csv: JString,
) -> jstring {
    let epoch: String = match env.get_string(&host_epoch) {
        Ok(value) => value.into(),
        Err(error) => {
            return return_json(
                &mut env,
                json!(BridgeError::from(format!("read epoch: {error}"))),
            )
        }
    };
    let csv: String = match env.get_string(&addresses_csv) {
        Ok(value) => value.into(),
        Err(error) => {
            return return_json(
                &mut env,
                json!(BridgeError::from(format!("read addresses: {error}"))),
            )
        }
    };
    let manager = match manager() {
        Ok(manager) => manager,
        Err(error) => return return_json(&mut env, json!(BridgeError::from(error))),
    };
    match manager.update_lan_addresses(&epoch, &csv) {
        Ok(view) => env
            .new_string(view)
            .map(|value| value.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        Err(error) => return_json(&mut env, json!(BridgeError::from(error))),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_xgrass_chat_node_NativeHostBridge_nativeCancelControlRequest(
    mut env: JNIEnv,
    _class: JClass,
    host_epoch: JString,
    request_id: JString,
) {
    let epoch: String = match env.get_string(&host_epoch) {
        Ok(value) => value.into(),
        Err(_) => return,
    };
    let request: String = match env.get_string(&request_id) {
        Ok(value) => value.into(),
        Err(_) => return,
    };
    if let Some(backend) = current_backend() {
        backend.cancel_request(&epoch, &request);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_xgrass_chat_node_NativeHostBridge_nativeOnControlState(
    mut env: JNIEnv,
    _class: JClass,
    host_epoch: JString,
    state_json: JString,
) {
    let epoch: String = match env.get_string(&host_epoch) {
        Ok(value) => value.into(),
        Err(_) => return,
    };
    let text: String = match env.get_string(&state_json) {
        Ok(value) => value.into(),
        Err(_) => return,
    };
    let projection: MobileControlProjection = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(_) => return,
    };
    if let Some(backend) = current_backend() {
        let expected = manager().ok().and_then(|manager| manager.host_epoch());
        if expected.as_deref() != Some(epoch.as_str()) {
            return;
        }
        backend.set_projection(MobileControlProjection {
            host_epoch: epoch,
            ..projection
        });
    }
}

#[no_mangle]
pub extern "system" fn Java_com_xgrass_chat_node_NativeHostBridge_nativeOnActionResult(
    mut env: JNIEnv,
    _class: JClass,
    host_epoch: JString,
    request_id: JString,
    result_json: JString,
    image: JByteArray,
) {
    let epoch: String = match env.get_string(&host_epoch) {
        Ok(value) => value.into(),
        Err(_) => return,
    };
    let request_id: String = match env.get_string(&request_id) {
        Ok(value) => value.into(),
        Err(_) => return,
    };
    let text: String = match env.get_string(&result_json) {
        Ok(value) => value.into(),
        Err(_) => return,
    };
    let Some(backend) = current_backend() else {
        return;
    };
    let expected = manager().ok().and_then(|manager| manager.host_epoch());
    if expected.as_deref() != Some(epoch.as_str()) {
        return;
    }
    let mut result: MobileActionResult = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(error) => {
            backend.complete(
                &request_id,
                Err(MobileControlError::new(
                    "ACTION_FAILED",
                    format!("invalid action result JSON: {error}"),
                )),
            );
            return;
        }
    };
    if result.request_id.is_empty() {
        result.request_id = request_id.clone();
    }
    if result.request_id != request_id {
        backend.complete(
            &request_id,
            Err(MobileControlError::new(
                "ACTION_FAILED",
                "action result request id mismatch",
            )),
        );
        return;
    }
    let image = if image.is_null() {
        None
    } else {
        match env.convert_byte_array(&image) {
            Ok(bytes) if !bytes.is_empty() => Some(MobileImage {
                media_type: "image/png".into(),
                bytes,
                width: None,
                height: None,
            }),
            _ => None,
        }
    };
    backend.complete(&request_id, Ok(MobileActionResponse { result, image }));
}

#[no_mangle]
pub extern "system" fn Java_com_xgrass_chat_node_NativeHostBridge_nativeLiveCommand(
    mut env: JNIEnv,
    _class: JClass,
    host_epoch: JString,
    command_json: JString,
) -> jstring {
    let epoch: String = match env.get_string(&host_epoch) {
        Ok(value) => value.into(),
        Err(error) => {
            return return_json(
                &mut env,
                json!({ "ok": false, "code": "TOOL_ERROR", "message": format!("read epoch: {error}") }),
            )
        }
    };
    let command: String = match env.get_string(&command_json) {
        Ok(value) => value.into(),
        Err(error) => {
            return return_json(
                &mut env,
                json!({ "ok": false, "code": "TOOL_ERROR", "message": format!("read command: {error}") }),
            )
        }
    };
    let manager = match manager() {
        Ok(manager) => manager,
        Err(error) => {
            return return_json(
                &mut env,
                json!({ "ok": false, "code": "CONTROL_NOT_GRANTED", "message": error }),
            )
        }
    };
    match manager.live_command(&epoch, &command) {
        Ok(raw) => env
            .new_string(raw)
            .map(|value| value.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        Err(error) => {
            let (code, message) = error
                .split_once(':')
                .map(|(code, rest)| (code.trim(), rest.trim()))
                .unwrap_or(("TOOL_ERROR", error.as_str()));
            return_json(
                &mut env,
                json!({ "ok": false, "code": code, "message": message }),
            )
        }
    }
}

#[allow(dead_code)]
fn unused(_env: &JNIEnv, _csv: &str) {
    let _ = parse_address_csv(_csv);
}
