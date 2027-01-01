//! Search, download and sidecar-sync Bilibili XML danmaku from the public
//! 弹幕盒子 / dmrepository index (https://danmubox.github.io/).
//!
//! The published search UI decrypts AES-256-ECB listings and downloads `.7z`
//! archives of XML. This module reimplements that protocol; it does not vendor
//! their GPL JavaScript.

use std::io::Cursor;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use aes::cipher::{BlockDecrypt, KeyInit};
use aes::Aes256;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sevenz_rust2::{ArchiveReader, Password};

use crate::cues;

const INDEX_TTL: Duration = Duration::from_secs(6 * 3600);
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_INDEX_BYTES: usize = 512 * 1024;
const MAX_ARCHIVE_BYTES: usize = 32 * 1024 * 1024;
const MAX_XML_BYTES: usize = 16 * 1024 * 1024;
const MAX_RESULTS: usize = 40;
const MAX_QUERY_CHARS: usize = 80;

/// Effective AES-256 key used by the published danmubox client (Utf8 of the
/// bundled passphrase, clamped to AES-256).
const AES_KEY: &[u8; 32] = b"jQoRm5OREM7S3qy3ZBgFV8EqPAP6jsZJ";

const SOURCES: &[&str] = &[
    "bilibili",
    "优酷",
    "爱奇艺",
    "腾讯",
    "第一弹",
    "动画疯",
    "AcFun",
    "搜狐",
];

const SERVER: &str = "dmrepository";

const INDEX_URLS: &[&str] = &[
    "https://dmrepository.github.io/list/",
    "https://dmrepository-list.vercel.app/",
];

const DOWNLOAD_URLS: &[&str] = &[
    "https://cdn.jsdelivr.net/gh/dmrepository/{repo}/{file}.7z",
    "https://testingcf.jsdelivr.net/gh/dmrepository/{repo}/{file}.7z",
    "https://fastly.jsdelivr.net/gh/dmrepository/{repo}/{file}.7z",
    "https://raw.githubusercontent.com/dmrepository/{repo}/master/{file}.7z",
];

const STRIP_TAGS: &[&str] = &[
    "1080p", "720p", "480p", "2160p", "4k", "uhd", "hdr", "hdr10", "web-dl", "webrip", "bluray",
    "blu-ray", "bdrip", "dvdrip", "x264", "x265", "h264", "h265", "hevc", "avc", "aac", "flac",
    "dts", "truehd", "10bit", "8bit", "chs", "cht", "sc", "tc", "gb", "big5", "mp4", "mkv", "ass",
    "srt", "web", "dl", "rip",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DanmakuBoxError {
    InvalidQuery,
    InvalidTarget,
    NotVideo,
    Network,
    Decrypt,
    Empty,
    Archive,
    TooLarge,
    Write,
}

impl DanmakuBoxError {
    pub fn status_code(&self) -> u16 {
        match self {
            Self::InvalidQuery | Self::InvalidTarget | Self::NotVideo => 400,
            Self::Empty => 404,
            Self::TooLarge => 413,
            Self::Decrypt | Self::Archive => 422,
            Self::Network => 502,
            Self::Write => 500,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidQuery => "invalid_query",
            Self::InvalidTarget => "invalid_danmaku_target",
            Self::NotVideo => "unsupported_media",
            Self::Network => "danmaku_network",
            Self::Decrypt => "danmaku_decrypt",
            Self::Empty => "danmaku_not_found",
            Self::Archive => "danmaku_archive",
            Self::TooLarge => "payload_too_large",
            Self::Write => "danmaku_write",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::InvalidQuery => "search query is empty or too long",
            Self::InvalidTarget => "danmaku download target is not allowed",
            Self::NotVideo => "danmaku sync is only available for video attachments",
            Self::Network => "unable to reach the danmaku index",
            Self::Decrypt => "unable to read the danmaku index",
            Self::Empty => "no matching danmaku was found",
            Self::Archive => "unable to extract danmaku xml",
            Self::TooLarge => "danmaku file is too large",
            Self::Write => "unable to write the danmaku sidecar",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DanmakuHit {
    pub id: String,
    pub name: String,
    pub from: String,
    pub size: u64,
    pub score: u32,
    pub package: bool,
    pub repo: String,
    pub file: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DanmakuSearchResponse {
    pub query: String,
    pub results: Vec<DanmakuHit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested: Option<DanmakuHit>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DanmakuSyncRequest {
    pub path: String,
    pub repo: String,
    pub file: String,
}

#[derive(Debug, Clone)]
struct IndexEntry {
    name: String,
    size: u64,
    source: usize,
    repo: String,
    file: String,
}

struct IndexCache {
    loaded_at: Instant,
    entries: Vec<IndexEntry>,
}

static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
static INDEX: Mutex<Option<IndexCache>> = Mutex::new(None);

fn http_client() -> Result<&'static reqwest::Client, DanmakuBoxError> {
    if let Some(client) = HTTP.get() {
        return Ok(client);
    }
    let client = reqwest::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .connect_timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::limited(4))
        .user_agent("xgrass-chat")
        .build()
        .map_err(|_| DanmakuBoxError::Network)?;
    Ok(HTTP.get_or_init(|| client))
}

fn is_video_source(path: &Path) -> bool {
    const VIDEO: &[&str] = &[
        "mp4", "webm", "mkv", "mov", "avi", "m4v", "ogv", "3gp", "ts", "m2ts", "wmv", "flv",
    ];
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| VIDEO.contains(&ext.to_ascii_lowercase().as_str()))
}

pub fn query_from_filename(name: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(name);
    let mut buf = String::new();
    let mut chars = stem.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '[' | '【' => {
                while let Some(next) = chars.next() {
                    if next == ']' || next == '】' {
                        break;
                    }
                }
            }
            '(' | '（' => {
                let mut inner = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == ')' || next == '）' {
                        closed = true;
                        break;
                    }
                    inner.push(next);
                }
                if closed && inner.chars().all(|c| c.is_ascii_digit()) && inner.len() == 4 {
                    if !buf.is_empty() {
                        buf.push(' ');
                    }
                    buf.push_str(&inner);
                }
            }
            '_' | '.' | '-' | '+' => buf.push(' '),
            other if other.is_whitespace() => buf.push(' '),
            other => buf.push(other),
        }
    }
    let tokens: Vec<String> = buf
        .split_whitespace()
        .filter(|token| {
            let lower = token.to_ascii_lowercase();
            !STRIP_TAGS.contains(&lower.as_str())
                && (token.len() > 1 || token.chars().any(|c| c.is_ascii_digit()))
        })
        .map(|token| token.to_string())
        .collect();
    let mut out = tokens.join(" ");
    out.truncate(MAX_QUERY_CHARS);
    out.trim().to_string()
}

fn normalize(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '丨' | '｜' | '|' | '_' | '.' | '-' | '+' | '·' | '：' | ':' | '/' | '\\' => ' ',
            other => other.to_lowercase().next().unwrap_or(other),
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn tokens(text: &str) -> Vec<String> {
    normalize(text)
        .split_whitespace()
        .filter(|token| token.len() > 1 || token.chars().any(|c| c.is_ascii_digit()))
        .map(|token| token.to_string())
        .collect()
}

fn episode_token(text: &str) -> Option<String> {
    let lower = normalize(text);
    let patterns = [
        regex_ep(&lower, "第", "话"),
        regex_ep(&lower, "第", "集"),
        regex_ep(&lower, "ep", ""),
        regex_ep(&lower, "e", ""),
    ];
    for found in patterns.into_iter().flatten() {
        return Some(found);
    }
    lower
        .split_whitespace()
        .find(|token| {
            token.chars().all(|c| c.is_ascii_digit()) && token.len() <= 3 && *token != "0"
        })
        .map(|token| token.trim_start_matches('0').to_string())
}

fn regex_ep(text: &str, prefix: &str, suffix: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let prefix_bytes = prefix.as_bytes();
    let mut i = 0;
    while i + prefix_bytes.len() < bytes.len() {
        if text[i..].starts_with(prefix) {
            let rest = &text[i + prefix.len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() {
                if suffix.is_empty()
                    || rest[digits.len()..].starts_with(suffix)
                    || rest[digits.len()..]
                        .starts_with(|c: char| c.is_whitespace() || !c.is_ascii_alphabetic())
                {
                    return Some(digits.trim_start_matches('0').to_string());
                }
            }
        }
        i += 1;
        while i < text.len() && !text.is_char_boundary(i) {
            i += 1;
        }
    }
    None
}

fn lcs_ratio(a: &str, b: &str) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let aa: Vec<char> = a.chars().collect();
    let bb: Vec<char> = b.chars().collect();
    let (n, m) = (aa.len(), bb.len());
    let mut prev = vec![0u16; m + 1];
    let mut cur = vec![0u16; m + 1];
    for i in 1..=n {
        for j in 1..=m {
            cur[j] = if aa[i - 1] == bb[j - 1] {
                prev[j - 1] + 1
            } else {
                prev[j].max(cur[j - 1])
            };
        }
        std::mem::swap(&mut prev, &mut cur);
        cur.fill(0);
    }
    let lcs = prev[m] as f32;
    lcs / n.max(m) as f32
}

pub fn score_match(query: &str, name: &str) -> u32 {
    let q = normalize(query);
    let n = normalize(name);
    if q.is_empty() || n.is_empty() {
        return 0;
    }
    let mut score = 0u32;
    if n == q {
        score += 1200;
    } else if n.contains(&q) {
        score += 900;
        if n.len() < q.len() + 12 {
            score += 80;
        }
    }
    let q_tokens = tokens(&q);
    let n_tokens = tokens(&n);
    if !q_tokens.is_empty() {
        let hits = q_tokens
            .iter()
            .filter(|token| {
                n_tokens
                    .iter()
                    .any(|other| other.contains(token.as_str()) || token.contains(other.as_str()))
            })
            .count();
        score += ((hits as f32 / q_tokens.len() as f32) * 500.0) as u32;
        if hits == q_tokens.len() {
            score += 120;
        }
    }
    score += (lcs_ratio(&q, &n) * 180.0) as u32;
    if let (Some(qe), Some(ne)) = (episode_token(&q), episode_token(&n)) {
        if qe == ne {
            score += 160;
        } else {
            score = score.saturating_sub(40);
        }
    }
    if name.contains("[弹幕包]") {
        score = score.saturating_sub(80);
    }
    if n.len() > q.len() + 40 {
        score = score.saturating_sub(20);
    }
    score
}

fn rank_hits(query: &str, entries: &[IndexEntry]) -> Vec<DanmakuHit> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let q_lower = q.to_lowercase();
    let mut hits: Vec<DanmakuHit> = entries
        .iter()
        .filter(|entry| {
            let lower = entry.name.to_lowercase();
            lower.contains(&q_lower) || score_match(q, &entry.name) >= 280
        })
        .map(|entry| {
            let score = score_match(q, &entry.name);
            DanmakuHit {
                id: format!("{SERVER}/{}/{}", entry.repo, entry.file),
                name: entry.name.clone(),
                from: SOURCES
                    .get(entry.source)
                    .copied()
                    .unwrap_or("未知")
                    .to_string(),
                size: entry.size,
                score,
                package: entry.name.contains("[弹幕包]"),
                repo: entry.repo.clone(),
                file: entry.file.clone(),
            }
        })
        .collect();
    hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.name.len().cmp(&b.name.len()))
    });
    hits.truncate(MAX_RESULTS);
    hits
}

pub fn pick_suggested(hits: &[DanmakuHit]) -> Option<DanmakuHit> {
    let top = hits.first()?;
    if top.score < 850 {
        return None;
    }
    if top.package && hits.iter().any(|hit| !hit.package && hit.score >= 700) {
        return None;
    }
    if hits.len() == 1 || top.score >= hits.get(1).map(|hit| hit.score + 120).unwrap_or(0) {
        return Some(top.clone());
    }
    None
}

fn decrypt_aes256_ecb(key: &[u8; 32], ciphertext: &[u8]) -> Result<Vec<u8>, DanmakuBoxError> {
    if ciphertext.is_empty() || ciphertext.len() % 16 != 0 {
        return Err(DanmakuBoxError::Decrypt);
    }
    let cipher = Aes256::new(key.into());
    let mut buf = ciphertext.to_vec();
    for chunk in buf.chunks_exact_mut(16) {
        cipher.decrypt_block(chunk.into());
    }
    let pad = *buf.last().unwrap_or(&0) as usize;
    if pad == 0 || pad > 16 || buf.len() < pad {
        return Err(DanmakuBoxError::Decrypt);
    }
    if !buf[buf.len() - pad..]
        .iter()
        .all(|byte| *byte as usize == pad)
    {
        return Err(DanmakuBoxError::Decrypt);
    }
    buf.truncate(buf.len() - pad);
    Ok(buf)
}

pub fn decrypt_index(body: &str) -> Result<String, DanmakuBoxError> {
    let trimmed = body.trim();
    let cipher = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .map_err(|_| DanmakuBoxError::Decrypt)?;
    let plain = decrypt_aes256_ecb(AES_KEY, &cipher)?;
    String::from_utf8(plain).map_err(|_| DanmakuBoxError::Decrypt)
}

fn parse_repo_entries(repo: &str, plain: &str) -> Vec<IndexEntry> {
    plain
        .split(';')
        .filter_map(|row| {
            let mut parts = row.splitn(4, ',');
            let name = parts.next()?.trim();
            if name.is_empty() {
                return None;
            }
            let size = parts.next()?.trim().parse::<f64>().ok()? as u64;
            let source = parts.next()?.trim().parse::<usize>().unwrap_or(99);
            let file = parts.next()?.trim().trim_end_matches(".7z");
            if !valid_file(file) {
                return None;
            }
            Some(IndexEntry {
                name: name.to_string(),
                size,
                source,
                repo: repo.to_string(),
                file: file.to_string(),
            })
        })
        .collect()
}

fn valid_repo(repo: &str) -> bool {
    let rest = match repo.strip_prefix("repo") {
        Some(rest) => rest,
        None => return false,
    };
    rest.len() == 3 && rest.bytes().all(|byte| byte.is_ascii_digit())
}

fn valid_file(file: &str) -> bool {
    let mut parts = file.split('/');
    let dir = parts.next().unwrap_or("");
    let hash = parts.next().unwrap_or("");
    parts.next().is_none()
        && dir.len() == 2
        && dir.bytes().all(|byte| byte.is_ascii_digit())
        && hash.len() == 32
        && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

async fn fetch_text(url: &str, max_bytes: usize) -> Result<String, DanmakuBoxError> {
    let client = http_client()?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|_| DanmakuBoxError::Network)?;
    if !response.status().is_success() {
        return Err(DanmakuBoxError::Network);
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| DanmakuBoxError::Network)?;
    if bytes.len() > max_bytes {
        return Err(DanmakuBoxError::TooLarge);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn fetch_bytes(url: &str, max_bytes: usize) -> Result<Vec<u8>, DanmakuBoxError> {
    let client = http_client()?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|_| DanmakuBoxError::Network)?;
    if !response.status().is_success() {
        return Err(DanmakuBoxError::Network);
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| DanmakuBoxError::Network)?;
    if bytes.len() > max_bytes {
        return Err(DanmakuBoxError::TooLarge);
    }
    Ok(bytes.to_vec())
}

async fn fetch_first_ok(urls: Vec<String>, max_bytes: usize) -> Result<String, DanmakuBoxError> {
    let mut last = DanmakuBoxError::Network;
    for url in urls {
        match fetch_text(&url, max_bytes).await {
            Ok(body) if !body.trim().is_empty() => return Ok(body),
            Ok(_) => last = DanmakuBoxError::Empty,
            Err(error) => last = error,
        }
    }
    Err(last)
}

async fn load_index() -> Result<Vec<IndexEntry>, DanmakuBoxError> {
    if let Ok(guard) = INDEX.lock() {
        if let Some(cache) = guard.as_ref() {
            if cache.loaded_at.elapsed() < INDEX_TTL {
                return Ok(cache.entries.clone());
            }
        }
    }
    let listing = fetch_first_ok(
        INDEX_URLS
            .iter()
            .map(|base| format!("{base}index"))
            .collect::<Vec<_>>(),
        8 * 1024,
    )
    .await?;
    let repos: Vec<String> = listing
        .split(',')
        .map(|item| item.trim().to_string())
        .filter(|item| valid_repo(item))
        .collect();
    if repos.is_empty() {
        return Err(DanmakuBoxError::Empty);
    }
    let mut entries = Vec::new();
    for repo in repos {
        let body = fetch_first_ok(
            INDEX_URLS
                .iter()
                .map(|base| format!("{base}{repo}"))
                .collect::<Vec<_>>(),
            MAX_INDEX_BYTES,
        )
        .await?;
        let plain = decrypt_index(&body)?;
        entries.extend(parse_repo_entries(&repo, &plain));
    }
    if entries.is_empty() {
        return Err(DanmakuBoxError::Empty);
    }
    if let Ok(mut guard) = INDEX.lock() {
        *guard = Some(IndexCache {
            loaded_at: Instant::now(),
            entries: entries.clone(),
        });
    }
    Ok(entries)
}

pub fn sanitize_query(raw: &str) -> Result<String, DanmakuBoxError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_QUERY_CHARS {
        return Err(DanmakuBoxError::InvalidQuery);
    }
    Ok(trimmed.to_string())
}

pub async fn search(query: &str) -> Result<DanmakuSearchResponse, DanmakuBoxError> {
    let query = sanitize_query(query)?;
    let entries = load_index().await?;
    let results = rank_hits(&query, &entries);
    let suggested = pick_suggested(&results);
    Ok(DanmakuSearchResponse {
        query,
        suggested,
        results,
    })
}

fn looks_like_danmaku_xml(body: &str) -> bool {
    let trimmed = body.trim_start();
    (trimmed.starts_with("<?xml") || trimmed.starts_with("<i") || trimmed.starts_with("<d"))
        && body.contains("<d p=")
}

fn pick_xml(files: &[(String, Vec<u8>)], video_stem: &str) -> Option<Vec<u8>> {
    let mut xmls: Vec<&(String, Vec<u8>)> = files
        .iter()
        .filter(|(name, bytes)| {
            let lower = name.to_ascii_lowercase();
            (lower.ends_with(".xml") || looks_like_danmaku_xml(&String::from_utf8_lossy(bytes)))
                && bytes.len() <= MAX_XML_BYTES
        })
        .collect();
    if xmls.is_empty() {
        return None;
    }
    xmls.sort_by_key(|(name, _)| std::cmp::Reverse(score_match(video_stem, name)));
    xmls.into_iter().next().map(|(_, bytes)| bytes.clone())
}

fn extract_xml(archive: &[u8], video_stem: &str) -> Result<Vec<u8>, DanmakuBoxError> {
    let cursor = Cursor::new(archive.to_vec());
    let mut reader =
        ArchiveReader::new(cursor, Password::empty()).map_err(|_| DanmakuBoxError::Archive)?;
    let mut files = Vec::new();
    reader
        .for_each_entries(|entry, reader| {
            if entry.is_directory() {
                return Ok(true);
            }
            if files.len() >= 80 {
                return Ok(false);
            }
            let name = entry.name().to_string();
            let mut body = Vec::new();
            std::io::copy(reader, &mut body)?;
            if body.len() <= MAX_XML_BYTES {
                files.push((name, body));
            }
            Ok(true)
        })
        .map_err(|_| DanmakuBoxError::Archive)?;
    pick_xml(&files, video_stem).ok_or(DanmakuBoxError::Archive)
}

async fn download_archive(repo: &str, file: &str) -> Result<Vec<u8>, DanmakuBoxError> {
    if !valid_repo(repo) || !valid_file(file) {
        return Err(DanmakuBoxError::InvalidTarget);
    }
    let mut last = DanmakuBoxError::Network;
    for template in DOWNLOAD_URLS {
        let url = template.replace("{repo}", repo).replace("{file}", file);
        match fetch_bytes(&url, MAX_ARCHIVE_BYTES).await {
            Ok(bytes) if bytes.len() > 16 => return Ok(bytes),
            Ok(_) => last = DanmakuBoxError::Archive,
            Err(error) => last = error,
        }
    }
    Err(last)
}

fn write_sidecar(media: &Path, xml: &[u8]) -> Result<(), DanmakuBoxError> {
    if xml.len() > MAX_XML_BYTES {
        return Err(DanmakuBoxError::TooLarge);
    }
    let text = String::from_utf8_lossy(xml);
    if !looks_like_danmaku_xml(&text) {
        return Err(DanmakuBoxError::Archive);
    }
    let dest = cues::sidecar_path(media, "xml").map_err(|_| DanmakuBoxError::Write)?;
    let tmp = dest.with_extension("xml.part");
    std::fs::write(&tmp, xml).map_err(|_| DanmakuBoxError::Write)?;
    std::fs::rename(&tmp, &dest).map_err(|_| DanmakuBoxError::Write)?;
    Ok(())
}

pub async fn sync_sidecar(
    media: &Path,
    repo: &str,
    file: &str,
) -> Result<cues::CueTrack, DanmakuBoxError> {
    if !is_video_source(media) {
        return Err(DanmakuBoxError::NotVideo);
    }
    if !valid_repo(repo) || !valid_file(file) {
        return Err(DanmakuBoxError::InvalidTarget);
    }
    let archive = download_archive(repo, file).await?;
    let stem = media
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("");
    let xml = extract_xml(&archive, stem)?;
    write_sidecar(media, &xml)?;
    Ok(cues::CueTrack {
        id: "sidecar:xml".into(),
        kind: "danmaku",
        label: "XML".into(),
        lang: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = "HBsmFsUgtYzWSLAp1qwFlDLEHpFQpqWbHGbdcLS4BXe1tgSkmWTJo+7C0/hewYOdPyQsN2tsRdisSbCzJvpxPTtTojTun6pPIhQ09mLM5TS+XdNEntvmV59JpYaW6voU7xCvBcwzElxeFQTYgoCqnrQl3JMmAG5EBqYklraNk1E=";

    #[test]
    fn decrypts_aes256_ecb_index_fixture() {
        let plain = decrypt_index(FIXTURE).unwrap();
        assert!(plain.contains("Fate/stay night"));
        assert!(plain.contains("进击的巨人 第01话"));
        let entries = parse_repo_entries("repo001", &plain);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].file, "01/aabbccddeeff00112233445566778899");
        assert!(valid_file(&entries[0].file));
    }

    #[test]
    fn filename_query_strips_release_tags() {
        let q = query_from_filename("[Subs] 进击的巨人 E01 [1080p][x265][CHS].mkv");
        assert!(q.contains("进击的巨人"));
        assert!(q.to_ascii_lowercase().contains("e01") || q.contains("01"));
        assert!(!q.to_ascii_lowercase().contains("1080p"));
        assert!(!q.to_ascii_lowercase().contains("x265"));
    }

    #[test]
    fn fuzzy_rank_prefers_episode_and_title() {
        let entries = [
            IndexEntry {
                name: "进击的巨人 第01话".into(),
                size: 10,
                source: 0,
                repo: "repo001".into(),
                file: "01/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            },
            IndexEntry {
                name: "进击的巨人 第02话".into(),
                size: 10,
                source: 0,
                repo: "repo001".into(),
                file: "01/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
            },
            IndexEntry {
                name: "[弹幕包]【进击的巨人】[01]".into(),
                size: 10,
                source: 0,
                repo: "repo001".into(),
                file: "01/cccccccccccccccccccccccccccccccc".into(),
            },
        ];
        let hits = rank_hits("进击的巨人 第01话", &entries);
        assert_eq!(hits[0].name, "进击的巨人 第01话");
        assert!(hits[0].score > hits[1].score);
        let suggested = pick_suggested(&hits).unwrap();
        assert_eq!(suggested.name, "进击的巨人 第01话");
    }

    #[test]
    fn rejects_path_escape_in_file_id() {
        assert!(!valid_file("../secret"));
        assert!(!valid_file("01/not-a-hash"));
        assert!(!valid_repo("repo1"));
        assert!(valid_repo("repo001"));
        assert!(valid_file("01/aabbccddeeff00112233445566778899"));
    }

    #[test]
    fn pick_xml_prefers_matching_name() {
        let files = vec![
            (
                "other.xml".into(),
                b"<i><d p=\"1,1,25,16777215,0,0,0,0\">x</d></i>".to_vec(),
            ),
            (
                "进击的巨人 第01话.xml".into(),
                b"<i><d p=\"1,1,25,16777215,0,0,0,0\">hi</d></i>".to_vec(),
            ),
        ];
        let xml = pick_xml(&files, "进击的巨人 第01话").unwrap();
        assert!(String::from_utf8_lossy(&xml).contains("hi"));
    }
}
