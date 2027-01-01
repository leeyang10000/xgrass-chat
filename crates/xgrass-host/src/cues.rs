//! Sidecar and embedded caption/lyric tracks for attachment previews.
//!
//! HLS packaging drops subtitle streams, so cues are read from the source file
//! (same-directory sidecar, or ffmpeg-extracted embedded text).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Serialize;
use tokio::process::Command;
use tokio::time::timeout;

use crate::hls;

const MAX_CUE_BYTES: u64 = 1024 * 1024;
const MAX_DANMAKU_BYTES: u64 = 16 * 1024 * 1024;

fn sidecar_max_bytes(path: &Path) -> u64 {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some("xml") | Some("json") => MAX_DANMAKU_BYTES,
        _ => MAX_CUE_BYTES,
    }
}
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const EXTRACT_TIMEOUT: Duration = Duration::from_secs(15);

const SIDECAR_AUDIO: &[&str] = &["lrc", "vtt", "srt"];
const SIDECAR_VIDEO: &[&str] = &["vtt", "srt"];
const SIDECAR_DANMAKU: &[&str] = &["xml", "json"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CueError {
    InvalidTrack,
    NotFound,
    TooLarge,
    Failed,
}

impl CueError {
    pub fn status_code(self) -> u16 {
        match self {
            Self::InvalidTrack => 400,
            Self::NotFound => 404,
            Self::TooLarge => 413,
            Self::Failed => 422,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidTrack => "invalid_cue_track",
            Self::NotFound => "cue_not_found",
            Self::TooLarge => "payload_too_large",
            Self::Failed => "cue_failed",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::InvalidTrack => "caption track id is not allowed",
            Self::NotFound => "caption track was not found",
            Self::TooLarge => "caption file is too large",
            Self::Failed => "unable to read caption track",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CueTrack {
    pub id: String,
    pub kind: &'static str,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
}

pub fn sidecar_exts(audio: bool) -> &'static [&'static str] {
    if audio {
        SIDECAR_AUDIO
    } else {
        SIDECAR_VIDEO
    }
}

pub fn parse_track_id(id: &str) -> Result<(&str, &str), CueError> {
    let (kind, rest) = id.split_once(':').ok_or(CueError::InvalidTrack)?;
    if rest.is_empty()
        || !rest
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err(CueError::InvalidTrack);
    }
    match kind {
        "sidecar" if matches!(rest, "vtt" | "srt" | "lrc" | "xml" | "json") => Ok((kind, rest)),
        "embedded" if rest == "uslt" || rest.bytes().all(|byte| byte.is_ascii_digit()) => {
            Ok((kind, rest))
        }
        _ => Err(CueError::InvalidTrack),
    }
}

pub fn sidecar_path(media: &Path, ext: &str) -> Result<PathBuf, CueError> {
    let ext = ext.to_ascii_lowercase();
    if !matches!(ext.as_str(), "vtt" | "srt" | "lrc" | "xml" | "json") {
        return Err(CueError::InvalidTrack);
    }
    let parent = media.parent().ok_or(CueError::InvalidTrack)?;
    let stem = media.file_stem().ok_or(CueError::InvalidTrack)?;
    if stem.to_string_lossy().contains(['/', '\\']) {
        return Err(CueError::InvalidTrack);
    }
    let path = parent.join(format!("{}.{ext}", stem.to_string_lossy()));
    if path.parent() != Some(parent) {
        return Err(CueError::InvalidTrack);
    }
    Ok(path)
}

fn sidecar_exists(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

pub fn list_sidecar_tracks(media: &Path, audio: bool) -> Vec<CueTrack> {
    sidecar_exts(audio)
        .iter()
        .filter_map(|ext| {
            let path = sidecar_path(media, ext).ok()?;
            if !sidecar_exists(&path) {
                return None;
            }
            Some(CueTrack {
                id: format!("sidecar:{ext}"),
                kind: "sidecar",
                label: ext.to_ascii_uppercase(),
                lang: None,
            })
        })
        .collect()
}

pub fn list_danmaku_tracks(media: &Path) -> Vec<CueTrack> {
    SIDECAR_DANMAKU
        .iter()
        .filter_map(|ext| {
            let path = sidecar_path(media, ext).ok()?;
            if !sidecar_exists(&path) {
                return None;
            }
            Some(CueTrack {
                id: format!("sidecar:{ext}"),
                kind: "danmaku",
                label: ext.to_ascii_uppercase(),
                lang: None,
            })
        })
        .collect()
}

fn is_audio_source(path: &Path) -> bool {
    const AUDIO: &[&str] = &[
        "mp3", "wav", "ogg", "oga", "m4a", "aac", "flac", "opus", "weba", "mid", "midi",
    ];
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| AUDIO.contains(&ext.to_ascii_lowercase().as_str()))
}

fn is_text_subtitle(codec: &str) -> bool {
    matches!(
        codec.to_ascii_lowercase().as_str(),
        "subrip"
            | "srt"
            | "ass"
            | "ssa"
            | "webvtt"
            | "mov_text"
            | "text"
            | "eia_608"
            | "subviewer"
            | "lrc"
            | "ttml"
    )
}

fn parse_lang(head: &str) -> Option<String> {
    let start = head.find('(')?;
    let end = head[start + 1..].find(')')?;
    let lang = head[start + 1..start + 1 + end].trim();
    if lang.is_empty() {
        None
    } else {
        Some(lang.to_string())
    }
}

pub fn parse_subtitle_streams(stderr: &str) -> Vec<(u32, Option<String>, String)> {
    let mut out = Vec::new();
    let mut s_index = 0u32;
    for line in stderr.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Stream #") else {
            continue;
        };
        let Some(at) = rest.find(": Subtitle: ") else {
            continue;
        };
        let head = &rest[..at];
        let codec = rest[at + ": Subtitle: ".len()..]
            .split(|ch: char| ch == ' ' || ch == ',' || ch == '(')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if is_text_subtitle(&codec) {
            out.push((s_index, parse_lang(head), codec));
        }
        s_index += 1;
    }
    out
}

fn parse_metadata_lyrics(raw: &str) -> Option<String> {
    let mut body = String::new();
    for line in raw.lines() {
        let line = line.trim();
        let lower = line.to_ascii_lowercase();
        let Some((_, value)) = line.split_once('=') else {
            if !body.is_empty() {
                body.push('\n');
                body.push_str(line);
            }
            continue;
        };
        if lower.starts_with("lyrics") || lower.starts_with("unsyncedlyrics") {
            body = value.to_string();
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn apply_no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = cmd;
}

async fn run_ffmpeg(
    ffmpeg: &Path,
    args: &[&str],
    limit: Duration,
) -> Result<(Vec<u8>, String), CueError> {
    let mut cmd = Command::new(ffmpeg);
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .args(args);
    apply_no_window(&mut cmd);
    let child = cmd.spawn().map_err(|_| CueError::Failed)?;
    let output = match timeout(limit, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        _ => return Err(CueError::Failed),
    };
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    Ok((output.stdout, stderr))
}

pub async fn list_embedded_tracks(data_dir: &Path, media: &Path) -> Vec<CueTrack> {
    let ffmpeg = hls::ffmpeg_binary(data_dir);
    let source = media.to_string_lossy().into_owned();
    let probe = run_ffmpeg(
        &ffmpeg,
        &["-hide_banner", "-nostdin", "-i", &source],
        PROBE_TIMEOUT,
    )
    .await
    .ok();
    let mut tracks = Vec::new();
    if let Some((_, stderr)) = probe {
        for (index, lang, codec) in parse_subtitle_streams(&stderr) {
            let label = lang.clone().unwrap_or_else(|| codec.to_ascii_uppercase());
            tracks.push(CueTrack {
                id: format!("embedded:{index}"),
                kind: "embedded",
                label,
                lang,
            });
        }
    }
    if is_audio_source(media) && tracks.is_empty() {
        if let Ok((stdout, _)) = run_ffmpeg(
            &ffmpeg,
            &[
                "-hide_banner",
                "-nostdin",
                "-i",
                &source,
                "-f",
                "ffmetadata",
                "pipe:1",
            ],
            PROBE_TIMEOUT,
        )
        .await
        {
            if parse_metadata_lyrics(&String::from_utf8_lossy(&stdout)).is_some() {
                tracks.push(CueTrack {
                    id: "embedded:uslt".into(),
                    kind: "embedded",
                    label: "USLT".into(),
                    lang: None,
                });
            }
        }
    }
    tracks
}

pub async fn list_tracks(data_dir: &Path, media: &Path) -> Vec<CueTrack> {
    let audio = is_audio_source(media);
    let mut tracks = list_sidecar_tracks(media, audio);
    if !audio {
        tracks.extend(list_danmaku_tracks(media));
    }
    tracks.extend(list_embedded_tracks(data_dir, media).await);
    tracks
}

fn sidecar_allowed(audio: bool, ext: &str) -> bool {
    sidecar_exts(audio).contains(&ext) || (!audio && SIDECAR_DANMAKU.contains(&ext))
}

fn read_sidecar_file(path: &Path) -> Result<String, CueError> {
    let meta = std::fs::metadata(path).map_err(|_| CueError::NotFound)?;
    if !meta.is_file() {
        return Err(CueError::NotFound);
    }
    if meta.len() > sidecar_max_bytes(path) {
        return Err(CueError::TooLarge);
    }
    let mut file = std::fs::File::open(path).map_err(|_| CueError::NotFound)?;
    let mut buf = String::new();
    std::io::Read::read_to_string(&mut file, &mut buf).map_err(|_| CueError::Failed)?;
    Ok(buf)
}

pub async fn read_track(data_dir: &Path, media: &Path, id: &str) -> Result<String, CueError> {
    let (kind, rest) = parse_track_id(id)?;
    match kind {
        "sidecar" => {
            let audio = is_audio_source(media);
            if !sidecar_allowed(audio, rest) {
                return Err(CueError::InvalidTrack);
            }
            let path = sidecar_path(media, rest)?;
            if !sidecar_exists(&path) {
                return Err(CueError::NotFound);
            }
            read_sidecar_file(&path)
        }
        "embedded" if rest == "uslt" => {
            let ffmpeg = hls::ffmpeg_binary(data_dir);
            let source = media.to_string_lossy().into_owned();
            let (stdout, _) = run_ffmpeg(
                &ffmpeg,
                &[
                    "-hide_banner",
                    "-nostdin",
                    "-i",
                    &source,
                    "-f",
                    "ffmetadata",
                    "pipe:1",
                ],
                EXTRACT_TIMEOUT,
            )
            .await?;
            parse_metadata_lyrics(&String::from_utf8_lossy(&stdout)).ok_or(CueError::NotFound)
        }
        "embedded" => {
            let index: u32 = rest.parse().map_err(|_| CueError::InvalidTrack)?;
            let ffmpeg = hls::ffmpeg_binary(data_dir);
            let source = media.to_string_lossy().into_owned();
            let map = format!("0:s:{index}");
            let (stdout, stderr) = run_ffmpeg(
                &ffmpeg,
                &[
                    "-hide_banner",
                    "-nostdin",
                    "-i",
                    &source,
                    "-map",
                    &map,
                    "-f",
                    "webvtt",
                    "pipe:1",
                ],
                EXTRACT_TIMEOUT,
            )
            .await?;
            if stdout.is_empty() {
                if stderr.to_ascii_lowercase().contains("no such file") {
                    return Err(CueError::Failed);
                }
                return Err(CueError::NotFound);
            }
            if stdout.len() as u64 > MAX_CUE_BYTES {
                return Err(CueError::TooLarge);
            }
            String::from_utf8(stdout).map_err(|_| CueError::Failed)
        }
        _ => Err(CueError::InvalidTrack),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn sidecar_path_stays_in_the_media_directory() {
        let media = Path::new("/tmp/uploads/song.mp3");
        let path = sidecar_path(media, "lrc").unwrap();
        assert_eq!(path.file_name().unwrap(), "song.lrc");
        assert_eq!(path.parent(), media.parent());
        assert!(sidecar_path(media, "vtt/../../etc").is_err());
        assert!(sidecar_path(media, "txt").is_err());
        assert!(parse_track_id("sidecar:lrc").is_ok());
        assert!(parse_track_id("sidecar:xml").is_ok());
        assert!(parse_track_id("sidecar:json").is_ok());
        assert!(parse_track_id("embedded:0").is_ok());
        assert!(parse_track_id("sidecar:vtt/../../x").is_err());
        assert!(parse_track_id("sidecar:txt").is_err());
        assert!(parse_track_id("file:///tmp").is_err());
    }

    #[test]
    fn list_danmaku_tracks_uses_danmaku_kind() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("clip.mp4");
        std::fs::write(&media, b"not-a-real-mp4").unwrap();
        std::fs::write(
            dir.path().join("clip.xml"),
            "<i><d p=\"1,1,25,16777215,0,0,0,0\">hi</d></i>",
        )
        .unwrap();
        std::fs::write(dir.path().join("clip.json"), "[[1,0,16777215,\"\",\"hi\"]]").unwrap();
        let listed = list_danmaku_tracks(&media);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, "sidecar:xml");
        assert_eq!(listed[0].kind, "danmaku");
        assert_eq!(listed[1].id, "sidecar:json");
        assert!(list_sidecar_tracks(&media, false)
            .iter()
            .all(|track| track.kind != "danmaku"));
        assert!(list_danmaku_tracks(&dir.path().join("song.mp3")).is_empty());
    }

    #[test]
    fn list_sidecar_tracks_only_returns_existing_whitelist_files() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("clip.mp4");
        std::fs::write(&media, b"not-a-real-mp4").unwrap();
        std::fs::write(dir.path().join("clip.vtt"), "WEBVTT\n").unwrap();
        std::fs::write(
            dir.path().join("clip.srt"),
            "1\n00:00:00,000 --> 00:00:01,000\nHi\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("clip.lrc"), "[00:00.00]nope").unwrap();
        std::fs::write(dir.path().join("clip.txt"), "ignore").unwrap();
        let listed = list_sidecar_tracks(&media, false);
        let ids: Vec<_> = listed.iter().map(|track| track.id.as_str()).collect();
        assert_eq!(ids, ["sidecar:vtt", "sidecar:srt"]);
    }

    #[test]
    fn audio_sidecars_prefer_lrc() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("song.mp3");
        std::fs::write(&media, b"xx").unwrap();
        std::fs::write(dir.path().join("song.lrc"), "[00:01.00]hi").unwrap();
        let listed = list_sidecar_tracks(&media, true);
        assert_eq!(listed[0].id, "sidecar:lrc");
    }

    #[test]
    fn parse_text_subtitle_streams_skips_bitmap() {
        let stderr = r#"
  Stream #0:0(eng): Video: h264
  Stream #0:1(eng): Audio: aac
  Stream #0:2(chi): Subtitle: subrip (default)
  Stream #0:3: Subtitle: hdmv_pgs_bitmap
  Stream #0:4(jpn): Subtitle: ass
"#;
        let streams = parse_subtitle_streams(stderr);
        assert_eq!(streams.len(), 2);
        assert_eq!(streams[0].0, 0);
        assert_eq!(streams[0].1.as_deref(), Some("chi"));
        assert_eq!(streams[1].0, 2);
        assert_eq!(streams[1].1.as_deref(), Some("jpn"));
    }

    #[test]
    fn sidecar_file_over_cap_is_too_large() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("song.mp3");
        let cue = dir.path().join("song.lrc");
        std::fs::write(&media, b"xx").unwrap();
        let mut file = std::fs::File::create(&cue).unwrap();
        file.write_all(&vec![b'a'; (MAX_CUE_BYTES as usize) + 8])
            .unwrap();
        drop(file);
        let err = read_sidecar_file(&cue).unwrap_err();
        assert_eq!(err, CueError::TooLarge);
    }
}
