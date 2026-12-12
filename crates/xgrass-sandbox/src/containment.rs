//! Path containment, ported from DSH `fs-sandbox/containment.ts`.
//!
//! Canonical spellings take the lexical fast path. When the spellings differ,
//! filesystem identity is the conservative fallback, which recognizes Windows
//! 8.3 aliases and case differences without weakening containment to a textual
//! approximation.

use std::path::{Component, Path, PathBuf};

/// Resolve `path` to the canonical key a mutation is checked (and then
/// performed) against. A missing suffix is appended to the deepest existing
/// canonical ancestor, so creating a new file inside the workspace is allowed.
pub fn canonical_key(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };

    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    let mut current = absolute.as_path();
    loop {
        if let Ok(mut canonical) = std::fs::canonicalize(current) {
            for part in suffix.iter().rev() {
                canonical.push(part);
            }
            return canonical;
        }
        match (current.parent(), current.file_name()) {
            (Some(parent), Some(name)) => {
                suffix.push(name.to_os_string());
                current = parent;
            }
            _ => return normalize_lexically(&absolute),
        }
    }
}

fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Whether `path` is `root` or a descendant of it. Both arguments are expected
/// to be canonical keys, though the identity fallback tolerates aliases.
pub fn is_path_under(path: &Path, root: &Path) -> bool {
    if is_lexically_under(path, root) {
        return true;
    }
    let Some(root_identity) = file_identity(root) else {
        return false;
    };
    let mut ancestor = path.to_path_buf();
    loop {
        if file_identity(&ancestor) == Some(root_identity) {
            return true;
        }
        match ancestor.parent() {
            Some(parent) if parent != ancestor => ancestor = parent.to_path_buf(),
            _ => return false,
        }
    }
}

fn is_lexically_under(path: &Path, root: &Path) -> bool {
    let path_parts = comparable_components(path);
    let root_parts = comparable_components(root);
    if path_parts.len() < root_parts.len() {
        return false;
    }
    path_parts
        .iter()
        .zip(root_parts.iter())
        .all(|(left, right)| left == right)
}

fn comparable_components(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|component| match component {
            Component::Prefix(prefix) => {
                Some(normalize_component(&prefix.as_os_str().to_string_lossy()))
            }
            Component::RootDir => Some(String::new()),
            Component::Normal(part) => Some(normalize_component(&part.to_string_lossy())),
            Component::ParentDir => Some("..".to_string()),
            Component::CurDir => None,
        })
        .collect()
}

fn normalize_component(value: &str) -> String {
    let value = value.trim_end_matches(['\\', '/']);
    if cfg!(windows) {
        value.to_lowercase()
    } else {
        value.to_string()
    }
}

#[cfg(windows)]
fn file_identity(path: &Path) -> Option<(u32, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let handle: HANDLE = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            null_mut(),
        )
    };
    if handle as isize == -1 {
        return None;
    }
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(handle, &mut info) };
    unsafe {
        CloseHandle(handle);
    }
    if ok == 0 {
        return None;
    }
    let index = ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64;
    Some((info.dwVolumeSerialNumber, index))
}

#[cfg(unix)]
fn file_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xgrass-contain-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn canonical_root_contains_new_and_existing_paths() {
        let dir = temp_dir();
        std::fs::write(dir.join("present.txt"), "x").unwrap();
        let root = canonical_key(&dir);
        assert!(is_path_under(
            &canonical_key(&dir.join("present.txt")),
            &root
        ));
        assert!(is_path_under(
            &canonical_key(&dir.join("missing/new.txt")),
            &root
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sibling_prefixes_are_not_contained() {
        let dir = temp_dir();
        let inside = canonical_key(&dir.join("workspace"));
        let sibling = canonical_key(&dir.join("workspace-extra/file.txt"));
        assert!(!is_path_under(&sibling, &inside));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn windows_case_spellings_share_the_same_root() {
        let dir = temp_dir();
        let root = canonical_key(&dir);
        let upper = PathBuf::from(dir.to_string_lossy().to_uppercase()).join("file.txt");
        assert!(is_path_under(&canonical_key(&upper), &root));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
