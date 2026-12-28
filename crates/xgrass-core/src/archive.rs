//! Read-only archive directory listings for attachment and library previews.
//!
//! Only zip/tar/tar.gz metadata is inspected. Nothing is extracted, written to
//! disk, or decompressed beyond the entry headers; unsupported formats (rar,
//! 7z, split archives, etc.) are rejected by the caller before reaching here.

use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::Path;

use flate2::read::GzDecoder;
use serde::Serialize;
use zip::result::ZipError;
use zip::ZipArchive;

/// Same cap as `/api/attachment` previews and app packages.
pub const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
/// Same entry cap as `xgrass-app` package imports.
pub const MAX_ARCHIVE_ENTRIES: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    Tar,
    Tgz,
}

impl ArchiveKind {
    /// Match compound suffixes first so `notes.tar.gz` is not mistaken for
    /// something else by a last-dot extension helper.
    pub fn from_name(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            Some(Self::Tgz)
        } else if lower.ends_with(".tar") {
            Some(Self::Tar)
        } else if lower.ends_with(".zip") {
            Some(Self::Zip)
        } else {
            None
        }
    }

    pub fn format(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Tar => "tar",
            Self::Tgz => "tgz",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntry {
    pub name: String,
    pub size: u64,
    pub compressed_size: Option<u64>,
    pub directory: bool,
    #[serde(rename = "unsafe")]
    pub unsafe_path: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub symlink: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveListing {
    pub format: &'static str,
    pub entries: Vec<ArchiveEntry>,
    pub truncated: bool,
    pub encrypted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveError {
    Unsupported,
    Invalid(String),
    Encrypted,
    TooLarge,
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => formatter.write_str("unsupported archive format"),
            Self::Invalid(message) => write!(formatter, "invalid archive: {message}"),
            Self::Encrypted => formatter.write_str("archive is encrypted"),
            Self::TooLarge => formatter.write_str("archive is too large to preview"),
        }
    }
}

impl std::error::Error for ArchiveError {}

/// List one archive file's metadata without extracting any entry bytes.
pub fn list_archive(path: &Path, kind: ArchiveKind) -> Result<ArchiveListing, ArchiveError> {
    let metadata = std::fs::metadata(path).map_err(io_error)?;
    if metadata.len() > MAX_ARCHIVE_BYTES {
        return Err(ArchiveError::TooLarge);
    }
    let file = File::open(path).map_err(io_error)?;
    list_archive_file(file, kind)
}

/// List one already-opened archive handle (used by Library artifact previews
/// after their workspace containment check) without reopening the path.
pub fn list_archive_file(file: File, kind: ArchiveKind) -> Result<ArchiveListing, ArchiveError> {
    match kind {
        ArchiveKind::Zip => list_zip(file),
        ArchiveKind::Tar => list_tar(file, "tar"),
        ArchiveKind::Tgz => list_tar(GzDecoder::new(file), "tgz"),
    }
}

fn list_zip<R: Read + Seek>(reader: R) -> Result<ArchiveListing, ArchiveError> {
    let archive = ZipArchive::new(reader).map_err(map_zip_error)?;
    let total = archive.len();
    let truncated = total > MAX_ARCHIVE_ENTRIES;
    let count = total.min(MAX_ARCHIVE_ENTRIES);
    let mut entries = Vec::with_capacity(count);
    let mut encrypted = false;
    for index in 0..count {
        // Central-directory metadata only; never read or inflate entry data.
        let entry = archive.by_index_data(index).map_err(map_zip_error)?;
        if entry.encrypted() {
            encrypted = true;
        }
        let raw_name = entry.name().map_err(map_zip_error)?;
        let symlink = entry.is_symlink();
        let directory = !symlink && entry.is_dir();
        entries.push(ArchiveEntry {
            name: display_name(&raw_name),
            size: if directory { 0 } else { entry.size() },
            compressed_size: Some(entry.compressed_size()),
            directory,
            unsafe_path: is_unsafe_entry_name(&raw_name),
            symlink,
        });
    }
    Ok(ArchiveListing {
        format: ArchiveKind::Zip.format(),
        entries,
        truncated,
        encrypted,
    })
}

fn list_tar<R: Read>(reader: R, format: &'static str) -> Result<ArchiveListing, ArchiveError> {
    let mut archive = tar::Archive::new(reader);
    let mut iter = archive.entries().map_err(map_tar_error)?;
    let mut entries = Vec::new();
    let mut truncated = false;
    loop {
        let next = match iter.next() {
            Some(Ok(entry)) => entry,
            Some(Err(error)) => return Err(map_tar_error(error)),
            None => break,
        };
        if entries.len() >= MAX_ARCHIVE_ENTRIES {
            truncated = true;
            break;
        }
        let entry_type = next.header().entry_type();
        let symlink = entry_type.is_symlink();
        let raw_bytes = next.path_bytes();
        let raw_name = String::from_utf8_lossy(&raw_bytes);
        let directory = !symlink && (entry_type.is_dir() || raw_name.ends_with('/'));
        entries.push(ArchiveEntry {
            name: display_name(&raw_name),
            size: if directory { 0 } else { next.size() },
            compressed_size: None,
            directory,
            unsafe_path: is_unsafe_entry_name(&raw_name),
            symlink,
        });
    }
    Ok(ArchiveListing {
        format,
        entries,
        truncated,
        encrypted: false,
    })
}

/// Replace path separators for display and scrub control characters.
pub fn display_name(raw: &str) -> String {
    raw.chars()
        .map(|character| match character {
            '\\' => '/',
            c if c.is_control() => '_',
            c => c,
        })
        .collect()
}

/// Flag zip-slip/absolute Windows paths so the UI can warn without extracting.
pub fn is_unsafe_entry_name(raw: &str) -> bool {
    if raw.contains('\0') {
        return true;
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return true;
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    normalized.split('/').any(|part| part == "..")
}

fn io_error(error: io::Error) -> ArchiveError {
    ArchiveError::Invalid(error.to_string())
}

fn map_tar_error(error: io::Error) -> ArchiveError {
    ArchiveError::Invalid(error.to_string())
}

fn map_zip_error(error: ZipError) -> ArchiveError {
    if matches!(error, ZipError::InvalidPassword) {
        return ArchiveError::Encrypted;
    }
    let message = error.to_string();
    let lower = message.to_ascii_lowercase();
    if lower.contains("password") || lower.contains("encrypt") {
        ArchiveError::Encrypted
    } else {
        ArchiveError::Invalid(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            if name.ends_with('/') {
                writer.add_directory(*name, options).unwrap();
            } else {
                writer.start_file(*name, options).unwrap();
                writer.write_all(data).unwrap();
            }
        }
        writer.finish().unwrap().into_inner()
    }

    fn tar_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (name, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, *name, *data).unwrap();
        }
        builder.into_inner().unwrap()
    }

    fn temp_archive(name: &str, bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        (dir, path)
    }

    #[test]
    fn detects_compound_supported_suffixes_only() {
        assert_eq!(ArchiveKind::from_name("a.ZIP"), Some(ArchiveKind::Zip));
        assert_eq!(ArchiveKind::from_name("a.tar"), Some(ArchiveKind::Tar));
        assert_eq!(ArchiveKind::from_name("a.tgz"), Some(ArchiveKind::Tgz));
        assert_eq!(
            ArchiveKind::from_name("notes.tar.gz"),
            Some(ArchiveKind::Tgz)
        );
        assert_eq!(ArchiveKind::from_name("notes.rar"), None);
        assert_eq!(ArchiveKind::from_name("notes.7z"), None);
        assert_eq!(ArchiveKind::from_name("notes.tar.xz"), None);
        assert_eq!(ArchiveKind::from_name("notes.zip.001"), None);
    }

    #[test]
    fn lists_zip_entries_and_marks_unsafe_names() {
        let bytes = zip_bytes(&[
            ("src/", b""),
            ("src/main.rs", b"fn main() {}\n"),
            ("../evil.txt", b"x"),
        ]);
        let (_dir, path) = temp_archive("bundle.zip", &bytes);
        let listing = list_archive(&path, ArchiveKind::Zip).unwrap();
        assert_eq!(listing.format, "zip");
        assert!(!listing.truncated);
        assert!(!listing.encrypted);
        assert_eq!(listing.entries.len(), 3);
        assert_eq!(listing.entries[0].name, "src/");
        assert!(listing.entries[0].directory);
        assert_eq!(listing.entries[1].name, "src/main.rs");
        assert_eq!(listing.entries[1].size, 13);
        assert!(listing.entries[1].compressed_size.is_some());
        assert!(!listing.entries[1].unsafe_path);
        assert_eq!(listing.entries[2].name, "../evil.txt");
        assert!(listing.entries[2].unsafe_path);
    }

    #[test]
    fn truncates_zip_listing_after_entry_limit() {
        let names: Vec<String> = (0..=MAX_ARCHIVE_ENTRIES)
            .map(|index| format!("file-{index}.txt"))
            .collect();
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for name in &names {
            writer.start_file(name, options).unwrap();
        }
        let bytes = writer.finish().unwrap().into_inner();
        let (_dir, path) = temp_archive("many.zip", &bytes);
        let listing = list_archive(&path, ArchiveKind::Zip).unwrap();
        assert!(listing.truncated);
        assert_eq!(listing.entries.len(), MAX_ARCHIVE_ENTRIES);
    }

    #[test]
    fn lists_minimal_tar_and_tar_gz() {
        let tar = tar_bytes(&[("notes/readme.txt", b"hello")]);
        let (_dir, tar_path) = temp_archive("notes.tar", &tar);
        let listing = list_archive(&tar_path, ArchiveKind::Tar).unwrap();
        assert_eq!(listing.format, "tar");
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].name, "notes/readme.txt");
        assert_eq!(listing.entries[0].size, 5);
        assert!(listing.entries[0].compressed_size.is_none());
        let json = serde_json::to_value(&listing).unwrap();
        assert!(json["entries"][0].get("compressedSize").is_some());

        let gz = gzip(&tar);
        let (_gz_dir, gz_path) = temp_archive("notes.tar.gz", &gz);
        let listing = list_archive(&gz_path, ArchiveKind::Tgz).unwrap();
        assert_eq!(listing.format, "tgz");
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].name, "notes/readme.txt");
        assert_eq!(listing.entries[0].size, 5);
    }

    #[test]
    fn empty_archives_list_empty() {
        let empty_zip = zip_bytes(&[]);
        let (_dir, path) = temp_archive("empty.zip", &empty_zip);
        let listing = list_archive(&path, ArchiveKind::Zip).unwrap();
        assert!(listing.entries.is_empty());
        assert!(!listing.truncated);

        let empty_tar = tar_bytes(&[]);
        let (_dir, path) = temp_archive("empty.tar", &empty_tar);
        let listing = list_archive(&path, ArchiveKind::Tar).unwrap();
        assert!(listing.entries.is_empty());
    }

    #[test]
    fn rejects_corrupt_archives() {
        let (_dir, path) = temp_archive("broken.zip", b"not a zip");
        assert!(matches!(
            list_archive(&path, ArchiveKind::Zip),
            Err(ArchiveError::Invalid(_))
        ));
        let (_dir, path) = temp_archive("broken.tar", b"not a tar");
        assert!(matches!(
            list_archive(&path, ArchiveKind::Tar),
            Err(ArchiveError::Invalid(_))
        ));
    }

    #[test]
    fn rejects_archives_over_preview_byte_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge.zip");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(MAX_ARCHIVE_BYTES + 1).unwrap();
        assert!(matches!(
            list_archive(&path, ArchiveKind::Zip),
            Err(ArchiveError::TooLarge)
        ));
    }

    #[test]
    fn display_names_replace_controls_and_backslashes() {
        assert_eq!(display_name("dir\\bad\u{0}name.txt"), "dir/bad_name.txt");
        assert!(is_unsafe_entry_name("\\absolute"));
        assert!(is_unsafe_entry_name("C:\\temp\\x"));
        assert!(is_unsafe_entry_name("a/../b"));
        assert!(!is_unsafe_entry_name("a/b"));
    }
}
