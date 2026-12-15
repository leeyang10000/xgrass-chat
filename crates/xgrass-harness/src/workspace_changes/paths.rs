//! Path classification and display forms for changed files.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// Slash-separated form of a path.
pub fn to_posix(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Strip the Windows verbatim `\\?\` prefix that `canonicalize` adds so paths
/// compare equal to the ones git and the UI show.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// Symlink-resolved path. A missing path is resolved through its nearest
/// existing ancestor so a file created through a symlinked directory has the
/// same spelling before and after it exists.
pub fn canonical_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    if let Ok(resolved) = std::fs::canonicalize(&absolute) {
        return strip_verbatim(&resolved);
    }
    let mut missing: Vec<OsString> = Vec::new();
    let mut head = absolute.clone();
    loop {
        match std::fs::canonicalize(&head) {
            Ok(base) => {
                let mut result = strip_verbatim(&base);
                for name in missing.iter().rev() {
                    result.push(name);
                }
                return result;
            }
            Err(_) => {
                let Some(name) = head.file_name().map(|name| name.to_os_string()) else {
                    return absolute;
                };
                let Some(parent) = head.parent().map(Path::to_path_buf) else {
                    return absolute;
                };
                if parent == head {
                    return absolute;
                }
                missing.push(name);
                head = parent;
            }
        }
    }
}

/// Whether `path` is `root` or lies under it.
pub fn is_inside(root: &Path, path: &Path) -> bool {
    path.starts_with(root)
}

/// Lexical relative path from one absolute path to another.
pub fn relative_path(from: &Path, to: &Path) -> PathBuf {
    let from_components: Vec<Component<'_>> = from.components().collect();
    let to_components: Vec<Component<'_>> = to.components().collect();
    let mut common = 0usize;
    while common < from_components.len()
        && common < to_components.len()
        && from_components[common] == to_components[common]
    {
        common += 1;
    }
    let mut result = PathBuf::new();
    for component in &from_components[common..] {
        if matches!(component, Component::Normal(_)) {
            result.push("..");
        }
    }
    for component in &to_components[common..] {
        result.push(component.as_os_str());
    }
    if result.as_os_str().is_empty() {
        result.push(".");
    }
    result
}

/// Canonical home directory, when the environment names one.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|value| !value.is_empty())
        .map(|value| canonical_path(Path::new(&value)))
}

/// Canonical spellings of the temporary directories scratch work may live in.
pub fn temporary_roots() -> Vec<PathBuf> {
    let roots = vec![canonical_path(&std::env::temp_dir())];
    #[cfg(unix)]
    let mut roots = roots;
    #[cfg(unix)]
    {
        let tmp = canonical_path(Path::new("/tmp"));
        if !roots.contains(&tmp) {
            roots.push(tmp);
        }
    }
    roots
}

/// Whether a file lives under a temporary root, where the model keeps scratch
/// work that never enters the change summary.
pub fn is_temporary_path(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| is_inside(root, path))
}

/// Sort key and label of a changed file.
pub fn display_path_of(
    absolute: &Path,
    cwd: &Path,
    root: &Path,
    home: Option<&Path>,
) -> String {
    if is_inside(cwd, absolute) || is_inside(root, absolute) {
        return to_posix(&relative_path(cwd, absolute));
    }
    if let Some(home) = home {
        if is_inside(home, absolute) {
            return format!("~/{}", to_posix(&relative_path(home, absolute)));
        }
    }
    to_posix(absolute)
}

/// Durable `path` field: relative inside the working directory, absolute
/// elsewhere, always slash-separated.
pub fn durable_path_of(absolute: &Path, cwd: &Path) -> String {
    if is_inside(cwd, absolute) {
        to_posix(&relative_path(cwd, absolute))
    } else {
        to_posix(absolute)
    }
}
