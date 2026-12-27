//! App logo: file validation and revision hashing.
//!
//! The manifest `logo` field is only syntax-checked in `manifest.rs`. This
//! module validates the file itself (regular file, no symlinks, inside
//! `app/`, size, PNG signature, square IHDR dimensions) and derives the opaque
//! `rev` used in `AppSummary.logo` and the `GET /api/apps/logo` cache key.
//!
//! A failing logo never fails an install or start: callers turn the `Err`
//! reason into an `AppDiagnostic` and fall back to the manifest `icon`. Reasons
//! never contain absolute paths.

use std::fmt;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::manifest::validate_logo_path;

/// Largest accepted logo file.
pub const LOGO_MAX_BYTES: u64 = 256 * 1024;
/// Smallest / largest accepted logo edge in pixels (the image must be square).
pub const LOGO_MIN_DIMENSION: u32 = 128;
pub const LOGO_MAX_DIMENSION: u32 = 1024;
/// A `rev` is `[A-Za-z0-9._-]{1,64}`; the host emits 12 lowercase hex digits
/// (the first 6 bytes of the SHA-256).
const LOGO_REV_HEX_BYTES: usize = 6;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
/// Signature + IHDR length/type + 13 data bytes + CRC.
const PNG_MIN_HEADER_BYTES: usize = 8 + 4 + 4 + 13 + 4;

/// A validated logo: opaque revision plus the PNG bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct AppLogo {
    pub rev: String,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for AppLogo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppLogo")
            .field("rev", &self.rev)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// Read and validate the logo at `relative` (already syntax-valid manifest
/// path) inside `app_dir`. Returns a short, path-free reason on failure.
pub(crate) fn load_logo(app_dir: &Path, relative: &str) -> Result<AppLogo, String> {
    validate_logo_path(relative).map_err(|error| error.message)?;
    let app_canon =
        std::fs::canonicalize(app_dir).map_err(|_| "app directory is not readable".to_string())?;

    // Walk component by component without following symlinks, so a symlinked
    // directory or file anywhere on the path is refused outright.
    let segments: Vec<&str> = relative.split('/').collect();
    let mut current = app_canon.clone();
    for (index, segment) in segments.iter().enumerate() {
        current.push(segment);
        let meta = match std::fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err("logo file not found".into());
            }
            Err(_) => return Err("logo file is not readable".into()),
        };
        if meta.file_type().is_symlink() {
            return Err("logo path must not contain symbolic links".into());
        }
        if index + 1 < segments.len() {
            if !meta.is_dir() {
                return Err("logo path crosses a non-directory".into());
            }
        } else {
            if !meta.is_file() {
                return Err("logo is not a regular file".into());
            }
            if meta.len() > LOGO_MAX_BYTES {
                return Err("logo is larger than 256 KiB".into());
            }
        }
    }
    let canonical =
        std::fs::canonicalize(&current).map_err(|_| "logo file is not readable".to_string())?;
    if !canonical.starts_with(&app_canon) || canonical == app_canon {
        return Err("logo path escapes the app directory".into());
    }

    let file =
        std::fs::File::open(&canonical).map_err(|_| "logo file is not readable".to_string())?;
    let handle_meta = file
        .metadata()
        .map_err(|_| "logo file is not readable".to_string())?;
    if !handle_meta.is_file() {
        return Err("logo is not a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(LOGO_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "logo file is not readable".to_string())?;
    if bytes.len() as u64 > LOGO_MAX_BYTES {
        return Err("logo is larger than 256 KiB".into());
    }

    let (width, height) = inspect_png(&bytes)?;
    if width != height {
        return Err(format!("logo must be square (got {width}x{height})"));
    }
    if !(LOGO_MIN_DIMENSION..=LOGO_MAX_DIMENSION).contains(&width) {
        return Err(format!(
            "logo size must be {LOGO_MIN_DIMENSION}-{LOGO_MAX_DIMENSION} px (got {width}x{height})"
        ));
    }
    Ok(AppLogo {
        rev: revision(&bytes),
        bytes,
    })
}

/// Check the PNG signature and read the IHDR width/height. Only the header is
/// inspected; the image data is never decoded.
fn inspect_png(bytes: &[u8]) -> Result<(u32, u32), String> {
    if bytes.len() < 8 || bytes[..8] != PNG_SIGNATURE {
        return Err("logo is not a PNG image".into());
    }
    if bytes.len() < PNG_MIN_HEADER_BYTES
        || bytes[8..12] != [0, 0, 0, 13]
        || &bytes[12..16] != b"IHDR"
    {
        return Err("logo PNG header is malformed".into());
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Ok((width, height))
}

/// First 12 lowercase hex digits of the SHA-256 of the file content.
fn revision(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut rev = String::with_capacity(LOGO_REV_HEX_BYTES * 2);
    for byte in &digest[..LOGO_REV_HEX_BYTES] {
        rev.push_str(&format!("{byte:02x}"));
    }
    rev
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = PNG_SIGNATURE.to_vec();
        bytes.extend_from_slice(&[0, 0, 0, 13]);
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.extend_from_slice(&[0xAB; 64]);
        bytes
    }

    fn temp_app(label: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "xgrass-logo-{label}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let app = root.join("app");
        std::fs::create_dir_all(app.join("assets")).unwrap();
        (root, app)
    }

    fn put(app: &Path, relative: &str, bytes: &[u8]) {
        std::fs::write(app.join(relative), bytes).unwrap();
    }

    #[test]
    fn accepts_a_square_png_and_derives_a_stable_rev() {
        let (root, app) = temp_app("ok");
        put(&app, "assets/logo.png", &png(256, 256));
        let logo = load_logo(&app, "assets/logo.png").unwrap();
        assert_eq!(logo.rev.len(), 12);
        assert!(logo
            .rev
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        assert_eq!(logo.bytes, png(256, 256));
        assert_eq!(load_logo(&app, "assets/logo.png").unwrap().rev, logo.rev);

        put(&app, "assets/logo.png", &png(512, 512));
        assert_ne!(load_logo(&app, "assets/logo.png").unwrap().rev, logo.rev);

        // Boundaries are inclusive; extension matching is case-insensitive.
        put(&app, "assets/Min.PNG", &png(128, 128));
        put(&app, "assets/max.png", &png(1024, 1024));
        assert!(load_logo(&app, "assets/Min.PNG").is_ok());
        assert!(load_logo(&app, "assets/max.png").is_ok());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_non_png_malformed_non_square_and_out_of_range() {
        let (root, app) = temp_app("bad");
        put(
            &app,
            "assets/text.png",
            b"definitely not a png, just text padding",
        );
        assert!(load_logo(&app, "assets/text.png")
            .unwrap_err()
            .contains("not a PNG"));
        put(
            &app,
            "assets/jpeg.png",
            &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F'],
        );
        assert!(load_logo(&app, "assets/jpeg.png")
            .unwrap_err()
            .contains("not a PNG"));
        put(&app, "assets/short.png", &PNG_SIGNATURE);
        assert!(load_logo(&app, "assets/short.png")
            .unwrap_err()
            .contains("malformed"));
        let mut wrong_chunk = png(256, 256);
        wrong_chunk[12..16].copy_from_slice(b"IDAT");
        put(&app, "assets/chunk.png", &wrong_chunk);
        assert!(load_logo(&app, "assets/chunk.png")
            .unwrap_err()
            .contains("malformed"));

        put(&app, "assets/wide.png", &png(256, 128));
        assert!(load_logo(&app, "assets/wide.png")
            .unwrap_err()
            .contains("square"));
        for size in [0, 64, 127, 1025, 4096] {
            put(&app, "assets/size.png", &png(size, size));
            assert!(
                load_logo(&app, "assets/size.png")
                    .unwrap_err()
                    .contains("128-1024"),
                "{size}"
            );
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn enforces_the_size_limit_and_regular_file_rule() {
        let (root, app) = temp_app("size");
        let mut exact = png(256, 256);
        exact.resize(LOGO_MAX_BYTES as usize, 0);
        put(&app, "assets/exact.png", &exact);
        assert!(load_logo(&app, "assets/exact.png").is_ok());
        let mut over = png(256, 256);
        over.resize(LOGO_MAX_BYTES as usize + 1, 0);
        put(&app, "assets/over.png", &over);
        assert!(load_logo(&app, "assets/over.png")
            .unwrap_err()
            .contains("256 KiB"));

        assert!(load_logo(&app, "assets/missing.png")
            .unwrap_err()
            .contains("not found"));
        std::fs::create_dir_all(app.join("assets/dir.png")).unwrap();
        assert!(load_logo(&app, "assets/dir.png")
            .unwrap_err()
            .contains("regular file"));
        // Syntax violations never reach the filesystem.
        for bad in [
            "../outside.png",
            "/etc/x.png",
            "assets\\logo.png",
            "assets/logo.jpg",
        ] {
            assert!(load_logo(&app, bad).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks_and_path_escapes_without_leaking_paths() {
        use std::os::unix::fs::symlink;
        let (root, app) = temp_app("link");
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("real.png"), png(256, 256)).unwrap();

        // File symlink to a valid PNG outside the app.
        symlink(outside.join("real.png"), app.join("assets/link.png")).unwrap();
        let error = load_logo(&app, "assets/link.png").unwrap_err();
        assert!(error.contains("symbolic"), "{error}");
        assert!(!error.contains(root.to_str().unwrap()));

        // Directory symlink escaping the app root.
        symlink(&outside, app.join("escape")).unwrap();
        let error = load_logo(&app, "escape/real.png").unwrap_err();
        assert!(error.contains("symbolic"), "{error}");

        // Symlink to a valid PNG that stays inside the app is still refused.
        put(&app, "assets/inner.png", &png(256, 256));
        symlink(app.join("assets/inner.png"), app.join("assets/alias.png")).unwrap();
        assert!(load_logo(&app, "assets/alias.png")
            .unwrap_err()
            .contains("symbolic"));
        assert!(load_logo(&app, "assets/inner.png").is_ok());
        let _ = std::fs::remove_dir_all(root);
    }
}
