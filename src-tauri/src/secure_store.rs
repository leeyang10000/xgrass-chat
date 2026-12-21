//! OS-backed secret storage for desktop sessions and other credentials.
//!
//! On macOS the Data Protection Keychain is preferred. An item that exists in
//! the file-based login keychain under the same account name is migrated only
//! when the Data Protection backend is available and the write was verified by
//! reading it back. Missing entitlement falls back to the login keychain;
//! cancellation/denial/locked/other errors are returned as-is and never trigger
//! an implicit query against another backend.
//!
//! `server_session` -> `server_session_v2` format/source binding lives in the
//! UI layer; Rust only migrates the same key name between backends.

const SERVICE: &str = "com.xgrass.chat";
const SERVER_SESSION_KEY: &str = "server_session_v2";
const LEGACY_SERVER_SESSION_KEY: &str = "server_session";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoreErrorKind {
    Cancelled,
    Denied,
    Locked,
    Unavailable,
    MissingEntitlement,
    ReadbackMismatch,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoreError {
    pub kind: StoreErrorKind,
    /// Fixed OSStatus code when available (safe to log).
    pub status: Option<i32>,
    detail: Option<String>,
}

impl StoreError {
    fn new(kind: StoreErrorKind, status: Option<i32>, detail: Option<String>) -> Self {
        Self {
            kind,
            status,
            detail,
        }
    }

    fn other(message: impl Into<String>) -> Self {
        Self::new(StoreErrorKind::Other, None, Some(message.into()))
    }

    pub(crate) fn diag_code(&self) -> &'static str {
        match self.kind {
            StoreErrorKind::Cancelled => "cancelled",
            StoreErrorKind::Denied => "denied",
            StoreErrorKind::Locked => "locked",
            StoreErrorKind::Unavailable => "unavailable",
            StoreErrorKind::MissingEntitlement => "missing_entitlement",
            StoreErrorKind::ReadbackMismatch => "readback_mismatch",
            StoreErrorKind::Other => "other",
        }
    }

    fn user_message(&self, action: &str) -> String {
        let reason = match self.kind {
            StoreErrorKind::Cancelled => "用户取消了钥匙串访问".to_string(),
            StoreErrorKind::Denied => "钥匙串访问被拒绝".to_string(),
            StoreErrorKind::Locked => "钥匙串已锁定".to_string(),
            StoreErrorKind::Unavailable => "钥匙串不可用".to_string(),
            StoreErrorKind::MissingEntitlement => "缺少钥匙串权限配置".to_string(),
            StoreErrorKind::ReadbackMismatch => "写入后读回校验失败".to_string(),
            StoreErrorKind::Other => self
                .detail
                .clone()
                .unwrap_or_else(|| "未知的安全存储错误".to_string()),
        };
        format!("{action}安全存储失败：{reason}")
    }

    fn invoke_error(&self, action: &str) -> String {
        format!(
            "store_error:{}:{}",
            self.diag_code(),
            self.user_message(action)
        )
    }
}

trait SecretBackend {
    fn get(&self, key: &str) -> Result<Option<String>, StoreError>;
    fn set(&self, key: &str, value: &str) -> Result<(), StoreError>;
    fn delete(&self, key: &str) -> Result<(), StoreError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StoreTrace {
    stage: &'static str,
    backend: &'static str,
    result: &'static str,
    error: Option<&'static str>,
    error_code: Option<i32>,
}

impl StoreTrace {
    fn ok(stage: &'static str, backend: &'static str) -> Self {
        Self {
            stage,
            backend,
            result: "ok",
            error: None,
            error_code: None,
        }
    }

    fn absent(stage: &'static str, backend: &'static str) -> Self {
        Self {
            stage,
            backend,
            result: "absent",
            error: None,
            error_code: None,
        }
    }

    fn err(stage: &'static str, backend: &'static str, error: &StoreError) -> Self {
        Self {
            stage,
            backend,
            result: "error",
            error: Some(error.diag_code()),
            error_code: error.status,
        }
    }
}

thread_local! {
    static PRIMARY_MISSING_ENTITLEMENT: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

fn primary_missing_entitlement() -> bool {
    PRIMARY_MISSING_ENTITLEMENT.with(|flag| flag.get())
}

fn note_primary_missing_entitlement() {
    PRIMARY_MISSING_ENTITLEMENT.with(|flag| flag.set(true));
}

#[cfg(test)]
fn reset_primary_missing_entitlement() {
    PRIMARY_MISSING_ENTITLEMENT.with(|flag| flag.set(false));
}

#[derive(Debug, Clone, Default)]
struct ReadOutcome {
    value: Option<String>,
    backend: &'static str,
    migrated: bool,
    cleanup_failed: bool,
    migration_deferred: bool,
}

fn log_store_traces(app: &tauri::AppHandle, key: &str, traces: &[StoreTrace]) {
    for trace in traces {
        crate::diagnostics::log_session_event(
            app,
            &serde_json::json!({
                "op": "secure_store",
                "stage": trace.stage,
                "backend": trace.backend,
                "result": trace.result,
                "error": trace.error,
                "error_code": trace.error_code,
                "key": key,
                "version": key_version(key),
            }),
        );
    }
}

/// Read from the preferred backend. Legacy same-name migration is performed
/// only when the preferred backend is available and reports "not found":
/// write -> read back verify -> delete old item. Write/verify failure keeps the
/// old item untouched; cleanup failure never overwrites the verified new value.
/// A missing-entitlement write does not fail an already-authorized login-keychain
/// read; migration is deferred for the rest of the process.
fn get_with_backends<P: SecretBackend, L: SecretBackend>(
    primary: &P,
    legacy: &L,
    key: &str,
    traces: &mut Vec<StoreTrace>,
) -> Result<ReadOutcome, StoreError> {
    match primary.get(key) {
        Ok(Some(value)) => {
            traces.push(StoreTrace::ok("primary_get", "primary"));
            Ok(ReadOutcome {
                value: Some(value),
                backend: "primary",
                ..ReadOutcome::default()
            })
        }
        Ok(None) => {
            traces.push(StoreTrace::absent("primary_get", "primary"));
            match legacy.get(key) {
                Ok(None) => {
                    traces.push(StoreTrace::absent("login_get", "login_keychain"));
                    Ok(ReadOutcome {
                        backend: "primary",
                        ..ReadOutcome::default()
                    })
                }
                Ok(Some(value)) => {
                    traces.push(StoreTrace::ok("login_get", "login_keychain"));
                    if primary_missing_entitlement() {
                        return Ok(ReadOutcome {
                            value: Some(value),
                            backend: "login_keychain",
                            migration_deferred: true,
                            ..ReadOutcome::default()
                        });
                    }
                    migrate_login_item(primary, legacy, key, value, traces)
                }
                Err(error) => {
                    traces.push(StoreTrace::err("login_get", "login_keychain", &error));
                    Err(error)
                }
            }
        }
        Err(error) if error.kind == StoreErrorKind::MissingEntitlement => {
            traces.push(StoreTrace::err("primary_get", "primary", &error));
            note_primary_missing_entitlement();
            match legacy.get(key) {
                Ok(value) => {
                    traces.push(if value.is_some() {
                        StoreTrace::ok("login_get", "login_keychain")
                    } else {
                        StoreTrace::absent("login_get", "login_keychain")
                    });
                    Ok(ReadOutcome {
                        value,
                        backend: "login_keychain",
                        ..ReadOutcome::default()
                    })
                }
                Err(login_error) => {
                    traces.push(StoreTrace::err("login_get", "login_keychain", &login_error));
                    Err(login_error)
                }
            }
        }
        Err(error) => {
            traces.push(StoreTrace::err("primary_get", "primary", &error));
            Err(error)
        }
    }
}

fn migrate_login_item<P: SecretBackend, L: SecretBackend>(
    primary: &P,
    legacy: &L,
    key: &str,
    value: String,
    traces: &mut Vec<StoreTrace>,
) -> Result<ReadOutcome, StoreError> {
    match primary.set(key, &value) {
        Ok(()) => traces.push(StoreTrace::ok("migration_set", "primary")),
        Err(error) if error.kind == StoreErrorKind::MissingEntitlement => {
            traces.push(StoreTrace::err("migration_set", "primary", &error));
            note_primary_missing_entitlement();
            return Ok(ReadOutcome {
                value: Some(value),
                backend: "login_keychain",
                migration_deferred: true,
                ..ReadOutcome::default()
            });
        }
        Err(error) => {
            traces.push(StoreTrace::err("migration_set", "primary", &error));
            return Err(error);
        }
    }

    match primary.get(key) {
        Ok(Some(readback)) if readback == value => {
            traces.push(StoreTrace::ok("migration_verify", "primary"));
        }
        Ok(_) => {
            let error = StoreError::new(StoreErrorKind::ReadbackMismatch, None, None);
            traces.push(StoreTrace::err("migration_verify", "primary", &error));
            return Err(error);
        }
        Err(error) if error.kind == StoreErrorKind::MissingEntitlement => {
            traces.push(StoreTrace::err("migration_verify", "primary", &error));
            note_primary_missing_entitlement();
            return Ok(ReadOutcome {
                value: Some(value),
                backend: "login_keychain",
                migration_deferred: true,
                ..ReadOutcome::default()
            });
        }
        Err(error) => {
            traces.push(StoreTrace::err("migration_verify", "primary", &error));
            return Err(error);
        }
    }

    let cleanup_failed = match legacy.delete(key) {
        Ok(()) => {
            traces.push(StoreTrace::ok("cleanup", "login_keychain"));
            false
        }
        Err(error) => {
            traces.push(StoreTrace::err("cleanup", "login_keychain", &error));
            true
        }
    };
    Ok(ReadOutcome {
        value: Some(value),
        backend: "primary",
        migrated: true,
        cleanup_failed,
        migration_deferred: false,
    })
}

/// Write to the preferred backend, falling back only for a missing entitlement.
/// Primary writes are verified by reading back the stored value.
fn set_with_backends<P: SecretBackend, L: SecretBackend>(
    primary: &P,
    legacy: &L,
    key: &str,
    value: &str,
) -> Result<&'static str, StoreError> {
    match primary.set(key, value) {
        Ok(()) => match primary.get(key)? {
            Some(readback) if readback == value => Ok("primary"),
            _ => Err(StoreError::new(
                StoreErrorKind::ReadbackMismatch,
                None,
                None,
            )),
        },
        Err(error) if error.kind == StoreErrorKind::MissingEntitlement => {
            legacy.set(key, value)?;
            Ok("login_keychain")
        }
        Err(error) => Err(error),
    }
}

/// Delete from both backends when the preferred backend is available so a
/// pre-migration legacy entry cannot resurrect an old session. Cleanup failure
/// is returned to the caller (visible) after attempting the remaining delete.
fn delete_with_backends<P: SecretBackend, L: SecretBackend>(
    primary: &P,
    legacy: &L,
    key: &str,
) -> Result<&'static str, StoreError> {
    match primary.delete(key) {
        Ok(()) => {
            legacy.delete(key)?;
            Ok("primary")
        }
        Err(error) if error.kind == StoreErrorKind::MissingEntitlement => {
            legacy.delete(key)?;
            Ok("login_keychain")
        }
        Err(error) => Err(error),
    }
}

fn legacy_entry(key: &str) -> Result<keyring::Entry, StoreError> {
    keyring::Entry::new(SERVICE, key).map_err(map_keyring_error)
}

#[cfg(target_os = "macos")]
fn keyring_status(error: &keyring::Error) -> Option<i32> {
    let inner: &(dyn std::error::Error + Send + Sync) = match error {
        keyring::Error::PlatformFailure(error) | keyring::Error::NoStorageAccess(error) => {
            error.as_ref()
        }
        _ => return None,
    };
    let plain: &dyn std::error::Error = inner;
    plain
        .downcast_ref::<security_framework::base::Error>()
        .map(|error| error.code())
}

fn map_keyring_error(error: keyring::Error) -> StoreError {
    if matches!(error, keyring::Error::NoEntry) {
        return StoreError::new(StoreErrorKind::Other, None, Some("no entry".into()));
    }
    #[cfg(target_os = "macos")]
    if let Some(status) = keyring_status(&error) {
        return classify_status(status);
    }
    match &error {
        keyring::Error::NoStorageAccess(_) => {
            StoreError::new(StoreErrorKind::Unavailable, None, Some(error.to_string()))
        }
        keyring::Error::PlatformFailure(_) => {
            StoreError::new(StoreErrorKind::Other, None, Some(error.to_string()))
        }
        _ => StoreError::other(error.to_string()),
    }
}

fn legacy_get(key: &str) -> Result<Option<String>, StoreError> {
    match legacy_entry(key)?.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(map_keyring_error(error)),
    }
}

fn legacy_set(key: &str, value: &str) -> Result<(), StoreError> {
    legacy_entry(key)?
        .set_password(value)
        .map_err(map_keyring_error)
}

fn legacy_delete(key: &str) -> Result<(), StoreError> {
    match legacy_entry(key)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(map_keyring_error(error)),
    }
}

struct LoginKeychainBackend;

impl SecretBackend for LoginKeychainBackend {
    fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
        legacy_get(key)
    }

    fn set(&self, key: &str, value: &str) -> Result<(), StoreError> {
        legacy_set(key, value)
    }

    fn delete(&self, key: &str) -> Result<(), StoreError> {
        legacy_delete(key)
    }
}

fn key_version(key: &str) -> &'static str {
    if key == SERVER_SESSION_KEY {
        "v2"
    } else if key == LEGACY_SERVER_SESSION_KEY {
        "legacy"
    } else {
        "other"
    }
}

#[tauri::command]
pub fn secure_store_get(app: tauri::AppHandle, key: String) -> Result<Option<String>, String> {
    match get(&app, &key) {
        Ok(outcome) => {
            crate::diagnostics::log_session_event(
                &app,
                &serde_json::json!({
                    "op": "secure_store",
                    "stage": "get",
                    "key": key,
                    "version": key_version(&key),
                    "result": if outcome.value.is_some() { "ok" } else { "absent" },
                    "backend": outcome.backend,
                    "migrated": outcome.migrated,
                    "cleanup_failed": outcome.cleanup_failed,
                    "migration_deferred": outcome.migration_deferred,
                }),
            );
            Ok(outcome.value)
        }
        Err(error) => {
            crate::diagnostics::log_session_event(
                &app,
                &serde_json::json!({
                    "op": "secure_store",
                    "stage": "get",
                    "key": key,
                    "version": key_version(&key),
                    "result": "error",
                    "error": error.diag_code(),
                    "error_code": error.status,
                }),
            );
            Err(error.invoke_error("读取"))
        }
    }
}

#[tauri::command]
pub fn secure_store_set(app: tauri::AppHandle, key: String, value: String) -> Result<(), String> {
    match set(&app, &key, &value) {
        Ok(backend) => {
            crate::diagnostics::log_session_event(
                &app,
                &serde_json::json!({
                    "op": "secure_store",
                    "stage": "set",
                    "key": key,
                    "version": key_version(&key),
                    "result": "ok",
                    "backend": backend,
                }),
            );
            Ok(())
        }
        Err(error) => {
            crate::diagnostics::log_session_event(
                &app,
                &serde_json::json!({
                    "op": "secure_store",
                    "stage": "set",
                    "key": key,
                    "version": key_version(&key),
                    "result": "error",
                    "error": error.diag_code(),
                    "error_code": error.status,
                }),
            );
            Err(error.invoke_error("写入"))
        }
    }
}

#[tauri::command]
pub fn secure_store_delete(app: tauri::AppHandle, key: String) -> Result<(), String> {
    match delete(&app, &key) {
        Ok(backend) => {
            crate::diagnostics::log_session_event(
                &app,
                &serde_json::json!({
                    "op": "secure_store",
                    "stage": "delete",
                    "key": key,
                    "version": key_version(&key),
                    "result": "ok",
                    "backend": backend,
                }),
            );
            Ok(())
        }
        Err(error) => {
            crate::diagnostics::log_session_event(
                &app,
                &serde_json::json!({
                    "op": "secure_store",
                    "stage": "delete",
                    "key": key,
                    "version": key_version(&key),
                    "result": "error",
                    "error": error.diag_code(),
                    "error_code": error.status,
                }),
            );
            Err(error.invoke_error("删除"))
        }
    }
}

fn get(app: &tauri::AppHandle, key: &str) -> Result<ReadOutcome, StoreError> {
    let mut traces = Vec::new();
    let result = {
        #[cfg(target_os = "macos")]
        {
            get_with_backends(
                &macos::DataProtectionBackend,
                &LoginKeychainBackend,
                key,
                &mut traces,
            )
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = &mut traces;
            match legacy_get(key) {
                Ok(value) => Ok(ReadOutcome {
                    value,
                    backend: "system_keyring",
                    ..ReadOutcome::default()
                }),
                Err(error) => Err(error),
            }
        }
    };
    log_store_traces(app, key, &traces);
    result
}

fn set(app: &tauri::AppHandle, key: &str, value: &str) -> Result<&'static str, StoreError> {
    let _ = app;
    #[cfg(target_os = "macos")]
    {
        set_with_backends(
            &macos::DataProtectionBackend,
            &LoginKeychainBackend,
            key,
            value,
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        legacy_set(key, value)?;
        Ok("system_keyring")
    }
}

fn delete(app: &tauri::AppHandle, key: &str) -> Result<&'static str, StoreError> {
    let _ = app;
    #[cfg(target_os = "macos")]
    {
        delete_with_backends(&macos::DataProtectionBackend, &LoginKeychainBackend, key)
    }
    #[cfg(not(target_os = "macos"))]
    {
        legacy_delete(key)?;
        Ok("system_keyring")
    }
}

#[cfg(target_os = "macos")]
#[allow(non_upper_case_globals)]
mod macos {
    use super::{classify_status, SecretBackend, StoreError, SERVICE};
    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::{CFData, CFDataRef};
    use core_foundation::dictionary::{CFDictionary, CFMutableDictionary};
    use core_foundation::string::{CFString, CFStringRef};
    use security_framework_sys::access_control::kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly;
    use security_framework_sys::base::{errSecDuplicateItem, errSecItemNotFound, errSecSuccess};
    use security_framework_sys::item::{
        kSecAttrAccount, kSecAttrService, kSecClass, kSecClassGenericPassword, kSecReturnData,
        kSecUseDataProtectionKeychain, kSecValueData,
    };
    use security_framework_sys::keychain_item::{
        SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate,
    };
    use std::ptr;

    // `security-framework-sys` does not expose the `kSecAttrAccessible` key.
    extern "C" {
        static kSecAttrAccessible: CFStringRef;
    }

    fn cf_string(ptr: CFStringRef) -> CFString {
        unsafe { CFString::wrap_under_get_rule(ptr) }
    }

    fn base_query(key: &str) -> CFMutableDictionary<CFString, CFType> {
        let mut dict = CFMutableDictionary::<CFString, CFType>::new();
        unsafe {
            dict.add(
                &cf_string(kSecClass),
                &cf_string(kSecClassGenericPassword).into_CFType(),
            );
            dict.add(
                &cf_string(kSecAttrService),
                &CFString::from(SERVICE).into_CFType(),
            );
            dict.add(
                &cf_string(kSecAttrAccount),
                &CFString::from(key).into_CFType(),
            );
            dict.add(
                &cf_string(kSecUseDataProtectionKeychain),
                &CFBoolean::true_value().into_CFType(),
            );
        }
        dict
    }

    fn data_query(key: &str) -> CFDictionary<CFString, CFType> {
        let mut query = base_query(key);
        unsafe {
            query.add(
                &cf_string(kSecReturnData),
                &CFBoolean::true_value().into_CFType(),
            );
        }
        query.to_immutable()
    }

    fn dp_get(key: &str) -> Result<Option<String>, StoreError> {
        let query = data_query(key);
        let mut result: CFTypeRef = ptr::null();
        let status = unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut result) };
        match status {
            errSecSuccess => {
                if result.is_null() {
                    return Err(StoreError::other("keychain returned no data"));
                }
                let data = unsafe { CFData::wrap_under_create_rule(result as CFDataRef) };
                let bytes = data.bytes();
                let value = std::str::from_utf8(bytes)
                    .map_err(|error| StoreError::other(error.to_string()))?
                    .to_string();
                Ok(Some(value))
            }
            errSecItemNotFound => Ok(None),
            status => Err(classify_status(status)),
        }
    }

    fn dp_set(key: &str, value: &str) -> Result<(), StoreError> {
        let bytes = value.as_bytes();
        let mut add = base_query(key);
        unsafe {
            add.add(
                &cf_string(kSecAttrAccessible),
                &cf_string(kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly).into_CFType(),
            );
            add.add(
                &cf_string(kSecValueData),
                &CFData::from_buffer(bytes).into_CFType(),
            );
        }
        let add = add.to_immutable();
        let status = unsafe { SecItemAdd(add.as_concrete_TypeRef(), ptr::null_mut()) };
        match status {
            errSecSuccess => return Ok(()),
            errSecDuplicateItem => {}
            status => return Err(classify_status(status)),
        }

        let search = base_query(key).to_immutable();
        let mut update = CFMutableDictionary::<CFString, CFType>::new();
        unsafe {
            update.add(
                &cf_string(kSecValueData),
                &CFData::from_buffer(bytes).into_CFType(),
            );
        }
        let update = update.to_immutable();
        let status =
            unsafe { SecItemUpdate(search.as_concrete_TypeRef(), update.as_concrete_TypeRef()) };
        if status == errSecSuccess {
            Ok(())
        } else {
            Err(classify_status(status))
        }
    }

    fn dp_delete(key: &str) -> Result<(), StoreError> {
        let query = base_query(key).to_immutable();
        let status = unsafe { SecItemDelete(query.as_concrete_TypeRef()) };
        match status {
            errSecSuccess | errSecItemNotFound => Ok(()),
            status => Err(classify_status(status)),
        }
    }

    pub(super) struct DataProtectionBackend;

    impl SecretBackend for DataProtectionBackend {
        fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
            dp_get(key)
        }

        fn set(&self, key: &str, value: &str) -> Result<(), StoreError> {
            dp_set(key, value)
        }

        fn delete(&self, key: &str) -> Result<(), StoreError> {
            dp_delete(key)
        }
    }
}

// errSecUserCanceled / errSecAuthFailed / errSecInteractionNotAllowed /
// errSecNotAvailable from SecBase.h; kept numeric so the classification is
// explicit and testable without touching the real keychain.
const ERR_SEC_USER_CANCELED: i32 = -128;
const ERR_SEC_AUTH_FAILED: i32 = -25293;
const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;
const ERR_SEC_NOT_AVAILABLE: i32 = -25291;
const ERR_SEC_NO_SUCH_KEYCHAIN: i32 = -25294;
const ERR_SEC_MISSING_ENTITLEMENT: i32 = -34018;

fn classify_status(status: i32) -> StoreError {
    let kind = match status {
        ERR_SEC_USER_CANCELED => StoreErrorKind::Cancelled,
        ERR_SEC_AUTH_FAILED => StoreErrorKind::Denied,
        ERR_SEC_INTERACTION_NOT_ALLOWED => StoreErrorKind::Locked,
        ERR_SEC_NOT_AVAILABLE | ERR_SEC_NO_SUCH_KEYCHAIN => StoreErrorKind::Unavailable,
        ERR_SEC_MISSING_ENTITLEMENT => StoreErrorKind::MissingEntitlement,
        _ => StoreErrorKind::Other,
    };
    let detail = if kind == StoreErrorKind::Other {
        #[cfg(target_os = "macos")]
        {
            Some(format!(
                "{} (OSStatus {status})",
                security_framework::base::Error::from_code(status)
            ))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Some(format!("OSStatus {status}"))
        }
    } else {
        Some(format!("OSStatus {status}"))
    };
    StoreError::new(kind, Some(status), detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct MockBackend {
        entries: RefCell<BTreeMap<String, String>>,
        fail_get: RefCell<Option<StoreError>>,
        fail_set: RefCell<Option<StoreError>>,
        fail_delete: RefCell<Option<StoreError>>,
        readback_mismatch: RefCell<bool>,
        log: RefCell<Vec<String>>,
        name: &'static str,
    }

    impl MockBackend {
        fn new(name: &'static str) -> Self {
            Self {
                name,
                ..Self::default()
            }
        }

        fn with_entry(name: &'static str, key: &str, value: &str) -> Self {
            let backend = Self::new(name);
            backend
                .entries
                .borrow_mut()
                .insert(key.to_string(), value.to_string());
            backend
        }

        fn has(&self, key: &str) -> bool {
            self.entries.borrow().contains_key(key)
        }

        fn push(&self, action: &str) {
            self.log
                .borrow_mut()
                .push(format!("{}:{}", self.name, action));
        }
    }

    impl SecretBackend for MockBackend {
        fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
            self.push(&format!("get:{key}"));
            if let Some(error) = self.fail_get.borrow().clone() {
                return Err(error);
            }
            if *self.readback_mismatch.borrow()
                && self.log.borrow().iter().any(|l| l.contains(":set:"))
            {
                return Ok(Some("tampered".into()));
            }
            Ok(self.entries.borrow().get(key).cloned())
        }

        fn set(&self, key: &str, value: &str) -> Result<(), StoreError> {
            self.push(&format!("set:{key}"));
            if let Some(error) = self.fail_set.borrow().clone() {
                return Err(error);
            }
            self.entries
                .borrow_mut()
                .insert(key.to_string(), value.to_string());
            Ok(())
        }

        fn delete(&self, key: &str) -> Result<(), StoreError> {
            self.push(&format!("delete:{key}"));
            if let Some(error) = self.fail_delete.borrow().clone() {
                return Err(error);
            }
            self.entries.borrow_mut().remove(key);
            Ok(())
        }
    }

    fn error(kind: StoreErrorKind) -> StoreError {
        StoreError::new(kind, None, None)
    }

    fn error_with_status(kind: StoreErrorKind, status: i32) -> StoreError {
        StoreError::new(kind, Some(status), None)
    }

    fn load(
        primary: &MockBackend,
        legacy: &MockBackend,
        key: &str,
    ) -> (Result<ReadOutcome, StoreError>, Vec<StoreTrace>) {
        reset_primary_missing_entitlement();
        let mut traces = Vec::new();
        let result = get_with_backends(primary, legacy, key, &mut traces);
        (result, traces)
    }

    #[test]
    fn absent_item_is_not_found_only_when_both_backends_report_no_entry() {
        let primary = MockBackend::new("dp");
        let legacy = MockBackend::new("login");
        let outcome = load(&primary, &legacy, "k").0.unwrap();
        assert_eq!(outcome.value, None);
        assert!(!outcome.migrated);
        assert_eq!(*primary.log.borrow(), vec!["dp:get:k".to_string()]);
        assert_eq!(*legacy.log.borrow(), vec!["login:get:k".to_string()]);
    }

    #[test]
    fn cancellation_and_denial_do_not_query_the_other_backend() {
        for kind in [
            StoreErrorKind::Cancelled,
            StoreErrorKind::Denied,
            StoreErrorKind::Locked,
            StoreErrorKind::Unavailable,
            StoreErrorKind::Other,
        ] {
            let primary = MockBackend::new("dp");
            *primary.fail_get.borrow_mut() = Some(error(kind));
            let legacy = MockBackend::with_entry("login", "k", "old-secret");
            let failure = load(&primary, &legacy, "k").0.unwrap_err();
            assert_eq!(failure.kind, kind);
            assert!(!legacy
                .log
                .borrow()
                .iter()
                .any(|line| line.starts_with("login:get")));
            assert!(legacy.has("k"));
        }
    }

    #[test]
    fn missing_entitlement_falls_back_to_login_keychain_for_all_operations() {
        let primary = MockBackend::new("dp");
        *primary.fail_get.borrow_mut() = Some(error(StoreErrorKind::MissingEntitlement));
        *primary.fail_set.borrow_mut() = Some(error(StoreErrorKind::MissingEntitlement));
        *primary.fail_delete.borrow_mut() = Some(error(StoreErrorKind::MissingEntitlement));
        let legacy = MockBackend::with_entry("login", "k", "legacy");

        let outcome = load(&primary, &legacy, "k").0.unwrap();
        assert_eq!(outcome.value.as_deref(), Some("legacy"));
        assert_eq!(outcome.backend, "login_keychain");
        assert!(!outcome.migrated);
        assert!(!outcome.migration_deferred);

        assert_eq!(
            set_with_backends(&primary, &legacy, "k", "next").unwrap(),
            "login_keychain"
        );
        assert_eq!(
            legacy.entries.borrow().get("k").map(String::as_str),
            Some("next")
        );

        assert_eq!(
            delete_with_backends(&primary, &legacy, "k").unwrap(),
            "login_keychain"
        );
        assert!(!legacy.has("k"));
    }

    #[test]
    fn same_name_migration_verifies_readback_then_deletes_old_item() {
        let primary = MockBackend::new("dp");
        let legacy = MockBackend::with_entry("login", "k", "secret");
        let (result, traces) = load(&primary, &legacy, "k");
        let outcome = result.unwrap();
        assert_eq!(outcome.value.as_deref(), Some("secret"));
        assert!(outcome.migrated);
        assert!(!outcome.migration_deferred);
        assert!(!outcome.cleanup_failed);
        assert_eq!(
            traces.iter().map(|trace| trace.stage).collect::<Vec<_>>(),
            [
                "primary_get",
                "login_get",
                "migration_set",
                "migration_verify",
                "cleanup"
            ]
        );
        assert!(primary.has("k"));
        assert!(!legacy.has("k"));
        assert_eq!(
            *primary.log.borrow(),
            vec![
                "dp:get:k".to_string(),
                "dp:set:k".to_string(),
                "dp:get:k".to_string()
            ]
        );
        assert_eq!(
            *legacy.log.borrow(),
            vec!["login:get:k".to_string(), "login:delete:k".to_string()]
        );
    }

    #[test]
    fn migration_write_failure_keeps_legacy_item_and_does_not_delete_it() {
        let primary = MockBackend::new("dp");
        *primary.fail_set.borrow_mut() = Some(error(StoreErrorKind::Denied));
        let legacy = MockBackend::with_entry("login", "k", "secret");
        let failure = load(&primary, &legacy, "k").0.unwrap_err();
        assert_eq!(failure.kind, StoreErrorKind::Denied);
        assert!(legacy.has("k"));
        assert!(!legacy
            .log
            .borrow()
            .iter()
            .any(|line| line.contains("delete")));
        assert!(!primary.has("k"));
    }

    #[test]
    fn migration_write_missing_entitlement_returns_login_value_and_keeps_legacy() {
        let primary = MockBackend::new("dp");
        *primary.fail_set.borrow_mut() = Some(error_with_status(
            StoreErrorKind::MissingEntitlement,
            -34018,
        ));
        let legacy = MockBackend::with_entry("login", "k", "secret");
        let (result, traces) = load(&primary, &legacy, "k");
        let outcome = result.unwrap();
        assert_eq!(outcome.value.as_deref(), Some("secret"));
        assert_eq!(outcome.backend, "login_keychain");
        assert!(outcome.migration_deferred);
        assert!(!outcome.migrated);
        assert!(legacy.has("k"));
        assert!(!primary.has("k"));
        assert!(!legacy
            .log
            .borrow()
            .iter()
            .any(|line| line.contains("delete")));
        assert_eq!(
            traces
                .last()
                .map(|trace| (trace.stage, trace.error, trace.error_code)),
            Some(("migration_set", Some("missing_entitlement"), Some(-34018)))
        );

        let mut traces2 = Vec::new();
        let again = get_with_backends(&primary, &legacy, "k", &mut traces2).unwrap();
        assert_eq!(again.value.as_deref(), Some("secret"));
        assert!(again.migration_deferred);
        assert!(
            !primary
                .log
                .borrow()
                .iter()
                .skip(2)
                .any(|line| line.contains(":set:")),
            "second read must not retry a known-unsupported migration"
        );
    }

    #[test]
    fn migration_verify_missing_entitlement_returns_login_value() {
        struct VerifyMeBackend {
            inner: MockBackend,
        }
        impl SecretBackend for VerifyMeBackend {
            fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
                if self
                    .inner
                    .log
                    .borrow()
                    .iter()
                    .any(|line| line.contains(":set:"))
                {
                    self.inner.push(&format!("get:{key}"));
                    return Err(error_with_status(
                        StoreErrorKind::MissingEntitlement,
                        -34018,
                    ));
                }
                self.inner.get(key)
            }
            fn set(&self, key: &str, value: &str) -> Result<(), StoreError> {
                self.inner.set(key, value)
            }
            fn delete(&self, key: &str) -> Result<(), StoreError> {
                self.inner.delete(key)
            }
        }
        reset_primary_missing_entitlement();
        let primary = VerifyMeBackend {
            inner: MockBackend::new("dp"),
        };
        let legacy = MockBackend::with_entry("login", "k", "secret");
        let mut traces = Vec::new();
        let outcome = get_with_backends(&primary, &legacy, "k", &mut traces).unwrap();
        assert_eq!(outcome.value.as_deref(), Some("secret"));
        assert!(outcome.migration_deferred);
        assert!(!outcome.migrated);
        assert!(legacy.has("k"));
        assert_eq!(
            traces.last().map(|trace| trace.stage),
            Some("migration_verify")
        );
    }

    #[test]
    fn login_keychain_errors_are_not_masked_as_missing_entitlement() {
        let primary = MockBackend::new("dp");
        *primary.fail_get.borrow_mut() = Some(error(StoreErrorKind::MissingEntitlement));
        let legacy = MockBackend::with_entry("login", "k", "secret");
        *legacy.fail_get.borrow_mut() = Some(error(StoreErrorKind::Denied));
        let (result, traces) = load(&primary, &legacy, "k");
        let failure = result.unwrap_err();
        assert_eq!(failure.kind, StoreErrorKind::Denied);
        assert_eq!(
            traces
                .iter()
                .map(|trace| (trace.stage, trace.error))
                .collect::<Vec<_>>(),
            [
                ("primary_get", Some("missing_entitlement")),
                ("login_get", Some("denied")),
            ]
        );
    }

    #[test]
    fn migration_readback_mismatch_keeps_legacy_item() {
        let primary = MockBackend::new("dp");
        *primary.readback_mismatch.borrow_mut() = true;
        let legacy = MockBackend::with_entry("login", "k", "secret");
        let failure = load(&primary, &legacy, "k").0.unwrap_err();
        assert_eq!(failure.kind, StoreErrorKind::ReadbackMismatch);
        assert!(legacy.has("k"));
        assert!(!legacy
            .log
            .borrow()
            .iter()
            .any(|line| line.contains("delete")));
        assert!(failure.user_message("读取").contains("读回校验失败"));
    }

    #[test]
    fn migration_cleanup_failure_keeps_verified_new_value() {
        let primary = MockBackend::new("dp");
        let legacy = MockBackend::with_entry("login", "k", "secret");
        *legacy.fail_delete.borrow_mut() = Some(error(StoreErrorKind::Denied));
        let outcome = load(&primary, &legacy, "k").0.unwrap();
        assert_eq!(outcome.value.as_deref(), Some("secret"));
        assert!(outcome.migrated);
        assert!(outcome.cleanup_failed);
        assert_eq!(
            primary.entries.borrow().get("k").map(String::as_str),
            Some("secret")
        );
        assert!(legacy.has("k"));
    }

    #[test]
    fn delete_reports_legacy_cleanup_failure_visibly() {
        let primary = MockBackend::with_entry("dp", "k", "new");
        let legacy = MockBackend::with_entry("login", "k", "old");
        *legacy.fail_delete.borrow_mut() = Some(error(StoreErrorKind::Denied));
        let failure = delete_with_backends(&primary, &legacy, "k").unwrap_err();
        assert_eq!(failure.kind, StoreErrorKind::Denied);
        assert!(!primary.has("k"));
        assert!(legacy.has("k"));
        assert!(failure.user_message("删除").contains("拒绝"));
    }

    #[test]
    fn set_readback_mismatch_is_an_error() {
        let primary = MockBackend::new("dp");
        *primary.readback_mismatch.borrow_mut() = true;
        let legacy = MockBackend::new("login");
        let failure = set_with_backends(&primary, &legacy, "k", "secret").unwrap_err();
        assert_eq!(failure.kind, StoreErrorKind::ReadbackMismatch);
    }

    #[test]
    fn status_classification_is_explicit_and_keeps_system_code() {
        let cancelled = classify_status(ERR_SEC_USER_CANCELED);
        assert_eq!(cancelled.kind, StoreErrorKind::Cancelled);
        assert_eq!(cancelled.status, Some(-128));
        assert_eq!(
            classify_status(ERR_SEC_AUTH_FAILED).kind,
            StoreErrorKind::Denied
        );
        assert_eq!(
            classify_status(ERR_SEC_INTERACTION_NOT_ALLOWED).kind,
            StoreErrorKind::Locked
        );
        assert_eq!(
            classify_status(ERR_SEC_NOT_AVAILABLE).kind,
            StoreErrorKind::Unavailable
        );
        assert_eq!(
            classify_status(ERR_SEC_MISSING_ENTITLEMENT).kind,
            StoreErrorKind::MissingEntitlement
        );
        let unknown = classify_status(-12345);
        assert_eq!(unknown.kind, StoreErrorKind::Other);
        assert_eq!(unknown.status, Some(-12345));
        assert!(unknown.user_message("读取").contains("-12345"));
    }
}
