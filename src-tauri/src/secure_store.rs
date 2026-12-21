//! OS-backed secret storage for desktop sessions and other credentials.
//!
//! On macOS the Data Protection Keychain is used so items have no per-app
//! trusted-application ACL. Legacy `keyring` entries in the file-based login
//! keychain are migrated lazily on first read.

const SERVICE: &str = "com.xgrass.chat";
const SERVER_SESSION_KEY: &str = "server_session_v2";
const LEGACY_SERVER_SESSION_KEY: &str = "server_session";
const SERVER_URL_PREF_KEY: &str = "server_url";
const RELEASE_SERVER_URL: &str = "https://chat-server.example.com";
const DEV_DEFAULT_SERVER_URL: &str = "http://127.0.0.1:3100";

#[tauri::command]
pub fn secure_store_get(app: tauri::AppHandle, key: String) -> Result<Option<String>, String> {
    get(&app, &key)
}

#[tauri::command]
pub fn secure_store_set(key: String, value: String) -> Result<(), String> {
    set(&key, &value)
}

#[tauri::command]
pub fn secure_store_delete(key: String) -> Result<(), String> {
    delete(&key)
}

fn get(app: &tauri::AppHandle, key: &str) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        macos::get(app, key)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        legacy_get(key)
    }
}

fn set(key: &str, value: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::set(key, value)
    }
    #[cfg(not(target_os = "macos"))]
    {
        legacy_set(key, value)
    }
}

fn delete(key: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::delete(key)
    }
    #[cfg(not(target_os = "macos"))]
    {
        legacy_delete(key)
    }
}

fn legacy_entry(key: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, key).map_err(|error| error.to_string())
}

fn legacy_get(key: &str) -> Result<Option<String>, String> {
    match legacy_entry(key)?.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn legacy_set(key: &str, value: &str) -> Result<(), String> {
    legacy_entry(key)?
        .set_password(value)
        .map_err(|error| error.to_string())
}

fn legacy_delete(key: &str) -> Result<(), String> {
    match legacy_entry(key)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

/// Mirror `normalizeServerUrl` in `ui/src/serverClient.ts`.
#[cfg(target_os = "macos")]
fn normalize_server_origin(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return None;
    }
    let path = parsed.path();
    if !(path.is_empty() || path == "/") {
        return None;
    }
    Some(parsed.origin().ascii_serialization())
}

#[cfg(target_os = "macos")]
fn legacy_session_origin(app: &tauri::AppHandle) -> Option<String> {
    if !tauri::is_dev() {
        return Some(RELEASE_SERVER_URL.to_string());
    }
    match crate::desktop_prefs::get_pref(app, SERVER_URL_PREF_KEY) {
        Some(pref) if !pref.trim().is_empty() => normalize_server_origin(&pref),
        _ => Some(DEV_DEFAULT_SERVER_URL.to_string()),
    }
}

#[cfg(target_os = "macos")]
#[allow(non_upper_case_globals)]
mod macos {
    use super::{
        legacy_delete, legacy_get, legacy_session_origin, legacy_set, LEGACY_SERVER_SESSION_KEY,
        SERVER_SESSION_KEY,
    };
    use core_foundation::base::{CFType, CFTypeRef, OSStatus, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::{CFData, CFDataRef};
    use core_foundation::dictionary::{CFDictionary, CFMutableDictionary};
    use core_foundation::string::{CFString, CFStringRef};
    use security_framework::base::Error as SecurityError;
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

    // errSecMissingEntitlement from SecBase.h; Data Protection Keychain requires
    // a signed app with keychain-access-groups. Ad-hoc/dev builds may lack it.
    const ERR_SEC_MISSING_ENTITLEMENT: OSStatus = -34018;

    pub(super) enum DpError {
        MissingEntitlement,
        Failed(String),
    }

    fn cf_string(ptr: CFStringRef) -> CFString {
        unsafe { CFString::wrap_under_get_rule(ptr) }
    }

    fn status_text(status: OSStatus) -> String {
        SecurityError::from_code(status).to_string()
    }

    fn dp_error(status: OSStatus) -> DpError {
        if status == ERR_SEC_MISSING_ENTITLEMENT {
            DpError::MissingEntitlement
        } else {
            DpError::Failed(status_text(status))
        }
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
                &CFString::from(super::SERVICE).into_CFType(),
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

    fn dp_get(key: &str) -> Result<Option<String>, DpError> {
        let query = data_query(key);
        let mut result: CFTypeRef = ptr::null();
        let status = unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut result) };
        match status {
            errSecSuccess => {
                if result.is_null() {
                    return Err(DpError::Failed("keychain returned no data".into()));
                }
                let data = unsafe { CFData::wrap_under_create_rule(result as CFDataRef) };
                let bytes = data.bytes();
                let value = std::str::from_utf8(bytes)
                    .map_err(|error| DpError::Failed(error.to_string()))?
                    .to_string();
                Ok(Some(value))
            }
            errSecItemNotFound => Ok(None),
            status => Err(dp_error(status)),
        }
    }

    fn dp_set(key: &str, value: &str) -> Result<(), DpError> {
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
            status => return Err(dp_error(status)),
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
            Err(dp_error(status))
        }
    }

    fn dp_delete(key: &str) -> Result<(), DpError> {
        let query = base_query(key).to_immutable();
        let status = unsafe { SecItemDelete(query.as_concrete_TypeRef()) };
        match status {
            errSecSuccess | errSecItemNotFound => Ok(()),
            status => Err(dp_error(status)),
        }
    }

    fn migrate_legacy_session(app: &tauri::AppHandle) -> Result<Option<String>, String> {
        let raw = match legacy_get(LEGACY_SERVER_SESSION_KEY)? {
            Some(value) => value,
            None => return Ok(None),
        };
        let token = raw.trim();
        if token.is_empty() {
            // Nothing usable to migrate, but move the stale item out of the
            // login keychain so future reads never trigger a prompt again.
            dp_set(LEGACY_SERVER_SESSION_KEY, &raw).map_err(|error| match error {
                DpError::MissingEntitlement => "Data Protection Keychain unavailable".into(),
                DpError::Failed(message) => message,
            })?;
            let _ = legacy_delete(LEGACY_SERVER_SESSION_KEY);
            return Ok(None);
        }

        if let Some(server_url) = legacy_session_origin(app) {
            let envelope =
                serde_json::json!({ "serverUrl": server_url, "token": token }).to_string();
            dp_set(SERVER_SESSION_KEY, &envelope).map_err(|error| match error {
                DpError::MissingEntitlement => "Data Protection Keychain unavailable".into(),
                DpError::Failed(message) => message,
            })?;
            let _ = legacy_delete(LEGACY_SERVER_SESSION_KEY);
            return Ok(Some(envelope));
        }

        // The UI could not confirm the legacy origin (invalid saved server URL).
        // Move the raw value to the Data Protection Keychain anyway so the UI
        // can decide without touching the login keychain a second time.
        dp_set(LEGACY_SERVER_SESSION_KEY, &raw).map_err(|error| match error {
            DpError::MissingEntitlement => "Data Protection Keychain unavailable".into(),
            DpError::Failed(message) => message,
        })?;
        let _ = legacy_delete(LEGACY_SERVER_SESSION_KEY);
        Ok(None)
    }

    pub(super) fn get(app: &tauri::AppHandle, key: &str) -> Result<Option<String>, String> {
        match dp_get(key) {
            Ok(Some(value)) => return Ok(Some(value)),
            Ok(None) => {}
            Err(DpError::MissingEntitlement) => {
                // Unsigned/ad-hoc builds cannot use the Data Protection
                // Keychain. Preserve the legacy behavior instead of breaking
                // session storage.
                return legacy_get(key);
            }
            Err(DpError::Failed(message)) => {
                return Err(format!("读取安全存储失败：{message}"));
            }
        }

        if let Some(value) = legacy_get(key)? {
            dp_set(key, &value).map_err(|error| match error {
                DpError::MissingEntitlement => "Data Protection Keychain unavailable".to_string(),
                DpError::Failed(message) => format!("迁移安全存储失败：{message}"),
            })?;
            let _ = legacy_delete(key);
            return Ok(Some(value));
        }

        if key == SERVER_SESSION_KEY {
            return migrate_legacy_session(app);
        }
        Ok(None)
    }

    pub(super) fn set(key: &str, value: &str) -> Result<(), String> {
        match dp_set(key, value) {
            Ok(()) => Ok(()),
            Err(DpError::MissingEntitlement) => legacy_set(key, value),
            Err(DpError::Failed(message)) => Err(format!("写入安全存储失败：{message}")),
        }
    }

    pub(super) fn delete(key: &str) -> Result<(), String> {
        match dp_delete(key) {
            Ok(()) => {
                // Best-effort cleanup of any pre-migration login-keychain item.
                let _ = legacy_delete(key);
                Ok(())
            }
            Err(DpError::MissingEntitlement) => legacy_delete(key),
            Err(DpError::Failed(message)) => Err(format!("删除安全存储失败：{message}")),
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[test]
    fn normalizes_server_origins_like_the_ui() {
        assert_eq!(
            super::normalize_server_origin("https://chat-server.example.com/"),
            Some("https://chat-server.example.com".to_string())
        );
        assert_eq!(
            super::normalize_server_origin("  http://127.0.0.1:3100/// "),
            Some("http://127.0.0.1:3100".to_string())
        );
        assert_eq!(
            super::normalize_server_origin("http://localhost:80"),
            Some("http://localhost".to_string())
        );
        assert_eq!(super::normalize_server_origin("https://host/path"), None);
        assert_eq!(super::normalize_server_origin("https://user@host"), None);
        assert_eq!(super::normalize_server_origin("ftp://host"), None);
        assert_eq!(super::normalize_server_origin("not a url"), None);
    }
}
