//! On-demand HLS packaging for video and audio attachment previews.
//!
//! `ffmpeg` packages MPEG-TS segments with AAC-LC audio, copying video when
//! possible. Playlists rewrite segment names to authenticated
//! `/api/attachment/hls/seg` URLs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use tokio::process::Command;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use xgrass_core::runtime::RuntimeLayout;

const SEGMENT_PATTERN: &str = "seg_%05d.ts";
const PLAYLIST_NAME: &str = "index.m3u8";
const HLS_TIME_SECS: &str = "2";
const FIRST_SEGMENT_COPY: Duration = Duration::from_secs(12);
const FIRST_SEGMENT_TRANSCODE: Duration = Duration::from_secs(45);
/// Invalidate copy-muxed MP3-in-TS caches after switching audio to AAC-LC
/// and video copy to `-c:v copy -c:a aac`.
const PACKAGER_REVISION: &[u8] = b"aac-audio-video-2";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Starting,
    Copy,
    Transcode,
    Done,
    Failed,
}

struct JobState {
    phase: Phase,
    error: Option<String>,
}

pub struct HlsJob {
    pub dir: PathBuf,
    state: Mutex<JobState>,
    notify: Notify,
}

impl HlsJob {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            state: Mutex::new(JobState {
                phase: Phase::Starting,
                error: None,
            }),
            notify: Notify::new(),
        }
    }

    pub fn is_complete(&self) -> bool {
        self.state
            .lock()
            .map(|s| s.phase == Phase::Done)
            .unwrap_or(false)
    }

    pub fn error(&self) -> Option<String> {
        self.state.lock().ok()?.error.clone()
    }

    fn is_failed(&self) -> bool {
        self.state
            .lock()
            .map(|s| s.phase == Phase::Failed)
            .unwrap_or(true)
    }

    fn set_phase(&self, phase: Phase, error: Option<String>) {
        if let Ok(mut state) = self.state.lock() {
            state.phase = phase;
            state.error = error;
        }
        self.notify.notify_waiters();
    }

    pub async fn wait_ready(&self, timeout: Duration) -> Result<(), HlsError> {
        let outcome = tokio::time::timeout(timeout, async {
            loop {
                if self.playlist_has_segment() {
                    return Ok(());
                }
                if let Some(error) = self.error() {
                    return Err(HlsError::Failed(error));
                }
                tokio::select! {
                    _ = self.notify.notified() => {}
                    _ = tokio::time::sleep(Duration::from_millis(150)) => {}
                }
            }
        })
        .await;
        match outcome {
            Ok(result) => result,
            Err(_) => {
                if self.playlist_has_segment() {
                    Ok(())
                } else if let Some(error) = self.error() {
                    Err(HlsError::Failed(error))
                } else {
                    Err(HlsError::Timeout)
                }
            }
        }
    }

    fn playlist_path(&self) -> PathBuf {
        self.dir.join(PLAYLIST_NAME)
    }

    pub fn playlist_has_segment(&self) -> bool {
        let Ok(raw) = std::fs::read_to_string(self.playlist_path()) else {
            return first_segment_path(&self.dir).is_some();
        };
        raw.lines().any(|line| is_hls_segment_name(line.trim()))
            || first_segment_path(&self.dir).is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HlsError {
    FfmpegMissing,
    Failed(String),
    Timeout,
}

impl HlsError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::FfmpegMissing => "ffmpeg_missing",
            Self::Failed(_) => "hls_failed",
            Self::Timeout => "hls_timeout",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::FfmpegMissing => "视频预览需要 ffmpeg，请先完成运行时安装".into(),
            Self::Failed(_) => "无法将此视频转为可播放的 HLS 流".into(),
            Self::Timeout => "视频流准备超时".into(),
        }
    }
}

pub struct HlsPackager {
    data_dir: PathBuf,
    jobs: Mutex<HashMap<String, Arc<HlsJob>>>,
    shutdown: CancellationToken,
}

impl HlsPackager {
    pub fn new(data_dir: PathBuf, shutdown: CancellationToken) -> Self {
        Self {
            data_dir,
            jobs: Mutex::new(HashMap::new()),
            shutdown,
        }
    }

    pub fn ensure(&self, source: &Path) -> Result<Arc<HlsJob>, HlsError> {
        let key = cache_key(source);
        let dir = self.data_dir.join("preview-hls").join(&key);
        let mut jobs = self.jobs.lock().expect("hls job map");
        if let Some(existing) = jobs.get(&key) {
            if !existing.is_failed() {
                return Ok(existing.clone());
            }
            jobs.remove(&key);
        }
        if playlist_is_vod(&dir.join(PLAYLIST_NAME)) {
            let job = Arc::new(HlsJob::new(dir));
            job.set_phase(Phase::Done, None);
            jobs.insert(key, job.clone());
            return Ok(job);
        }
        let job = Arc::new(HlsJob::new(dir.clone()));
        jobs.insert(key, job.clone());
        drop(jobs);
        spawn_packager(
            self.data_dir.clone(),
            source.to_path_buf(),
            job.clone(),
            self.shutdown.clone(),
        );
        Ok(job)
    }

    pub fn job_for(&self, source: &Path) -> Option<Arc<HlsJob>> {
        let key = cache_key(source);
        self.jobs.lock().ok()?.get(&key).cloned()
    }
}

fn copy_first(source: &Path) -> bool {
    !source_is_audio(source)
}

fn cache_key(source: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(PACKAGER_REVISION);
    hasher.update([0]);
    hasher.update(source.to_string_lossy().as_bytes());
    hasher.update([0]);
    if let Ok(meta) = std::fs::metadata(source) {
        hasher.update(meta.len().to_le_bytes());
        hasher.update([0]);
        if let Ok(mtime) = meta.modified() {
            let nanos = mtime
                .duration_since(UNIX_EPOCH)
                .unwrap_or_else(|_| Duration::from_secs(0))
                .as_nanos();
            hasher.update(nanos.to_le_bytes());
        }
    } else {
        hasher.update(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
                .to_le_bytes(),
        );
    }
    format!("{:x}", hasher.finalize())
}

pub(crate) fn ffmpeg_binary(data_dir: &Path) -> PathBuf {
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let bundled = RuntimeLayout::for_data_dir(data_dir).ffmpeg_dir.join(name);
    if bundled.is_file() {
        bundled
    } else {
        PathBuf::from(name)
    }
}

fn spawn_packager(
    data_dir: PathBuf,
    source: PathBuf,
    job: Arc<HlsJob>,
    shutdown: CancellationToken,
) {
    tokio::spawn(async move {
        if let Err(error) = std::fs::create_dir_all(&job.dir) {
            job.set_phase(Phase::Failed, Some(format!("create hls cache: {error}")));
            return;
        }
        let ffmpeg = ffmpeg_binary(&data_dir);
        if copy_first(&source) {
            job.set_phase(Phase::Copy, None);
            let copy_ok = run_ffmpeg(
                &ffmpeg,
                &source,
                &job,
                false,
                FIRST_SEGMENT_COPY,
                shutdown.clone(),
            )
            .await;
            match copy_ok {
                Ok(true) => {
                    job.set_phase(Phase::Done, None);
                    return;
                }
                Ok(false) => {}
                Err(HlsError::FfmpegMissing) => {
                    job.set_phase(Phase::Failed, Some("ffmpeg missing".into()));
                    return;
                }
                Err(_) => {}
            }
            if job.playlist_has_segment() {
                // Copy produced a playable prefix even if it later failed.
                job.set_phase(Phase::Done, None);
                return;
            }
            let _ = std::fs::remove_file(job.playlist_path());
            for leftover in glob_segments(&job.dir) {
                let _ = std::fs::remove_file(leftover);
            }
        }
        job.set_phase(Phase::Transcode, None);
        match run_ffmpeg(
            &ffmpeg,
            &source,
            &job,
            true,
            FIRST_SEGMENT_TRANSCODE,
            shutdown,
        )
        .await
        {
            Ok(true) => job.set_phase(Phase::Done, None),
            Ok(false) if job.playlist_has_segment() => job.set_phase(Phase::Done, None),
            Ok(false) => {
                job.set_phase(Phase::Failed, Some("transcode produced no segments".into()))
            }
            Err(HlsError::FfmpegMissing) => {
                job.set_phase(Phase::Failed, Some("ffmpeg missing".into()));
            }
            Err(error) => job.set_phase(Phase::Failed, Some(error.message())),
        }
    });
}

/// Returns `Ok(true)` when ffmpeg exited 0, `Ok(false)` when it exited non-zero
/// after we already waited for the first segment (or it died early).
async fn run_ffmpeg(
    ffmpeg: &Path,
    source: &Path,
    job: &HlsJob,
    transcode: bool,
    ready: Duration,
    shutdown: CancellationToken,
) -> Result<bool, HlsError> {
    let playlist = job.dir.join(PLAYLIST_NAME);
    let segment = job.dir.join(SEGMENT_PATTERN);
    let mut cmd = Command::new(ffmpeg);
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .arg("-hide_banner")
        .arg("-nostdin")
        .arg("-loglevel")
        .arg("error")
        .arg("-y")
        .arg("-i")
        .arg(source)
        .arg("-sn")
        .arg("-dn");
    let audio_only = source_is_audio(source);
    if audio_only {
        cmd.arg("-vn").arg("-map").arg("0:a:0");
    } else {
        cmd.arg("-map").arg("0:v:0?").arg("-map").arg("0:a:0?");
        if transcode {
            cmd.arg("-c:v")
                .arg("libx264")
                .arg("-preset")
                .arg("veryfast")
                .arg("-crf")
                .arg("23")
                .arg("-pix_fmt")
                .arg("yuv420p")
                .arg("-g")
                .arg("48")
                .arg("-keyint_min")
                .arg("48")
                .arg("-sc_threshold")
                .arg("0");
        } else {
            cmd.arg("-c:v").arg("copy");
        }
    }
    cmd.arg("-c:a")
        .arg("aac")
        .arg("-profile:a")
        .arg("aac_low")
        .arg("-ac")
        .arg("2")
        .arg("-ar")
        .arg("44100")
        .arg("-b:a")
        .arg("128k")
        .arg("-f")
        .arg("hls")
        .arg("-hls_time")
        .arg(HLS_TIME_SECS)
        .arg("-hls_list_size")
        .arg("0")
        .arg("-hls_playlist_type")
        .arg("event")
        .arg("-hls_flags")
        .arg("independent_segments+temp_file+omit_endlist")
        .arg("-hls_segment_filename")
        .arg(&segment)
        .arg(&playlist);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(HlsError::FfmpegMissing);
        }
        Err(error) => return Err(HlsError::Failed(error.to_string())),
    };

    let first_ready = tokio::time::sleep(ready);
    tokio::pin!(first_ready);
    let mut saw_segment = false;
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Err(HlsError::Failed("cancelled".into()));
            }
            status = child.wait() => {
                let ok = status.map(|s| s.success()).unwrap_or(false);
                if job.playlist_has_segment() {
                    job.notify.notify_waiters();
                }
                return Ok(ok);
            }
            _ = &mut first_ready, if !saw_segment => {
                if job.playlist_has_segment() {
                    saw_segment = true;
                    job.notify.notify_waiters();
                } else {
                    let _ = child.start_kill();
                    let _ = child.wait().await;
                    return Ok(false);
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(120)), if !saw_segment => {
                if job.playlist_has_segment() {
                    saw_segment = true;
                    job.notify.notify_waiters();
                }
            }
        }
    }
}

fn first_segment_path(dir: &Path) -> Option<PathBuf> {
    let candidate = dir.join("seg_00000.ts");
    candidate.is_file().then_some(candidate)
}

fn glob_segments(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_hls_segment_name)
        })
        .collect()
}

fn playlist_is_vod(path: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    raw.lines().any(|line| line.trim() == "#EXT-X-ENDLIST")
        && raw.lines().any(|line| is_hls_segment_name(line.trim()))
}

fn source_is_audio(path: &Path) -> bool {
    const AUDIO: &[&str] = &[
        "mp3", "wav", "ogg", "oga", "m4a", "aac", "flac", "opus", "weba", "mid", "midi",
    ];
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| AUDIO.contains(&ext.to_ascii_lowercase().as_str()))
}

pub fn is_hls_segment_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 12
        && bytes.starts_with(b"seg_")
        && bytes.ends_with(b".ts")
        && bytes[4..9].iter().all(|b| b.is_ascii_digit())
}

pub fn encode_hls_path(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let mut out = String::with_capacity(normalized.len());
    for byte in normalized.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Sum `#EXTINF` (and `#EXT-X-XGRASS-DURATION` if present) so players can
/// render a seek bar while ffmpeg's EVENT playlist still lacks ENDLIST.
pub fn playlist_duration_secs(raw: &str) -> f64 {
    let mut tagged = 0.0;
    let mut extinf = 0.0;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("#EXT-X-XGRASS-DURATION:") {
            if let Ok(value) = rest.trim().parse::<f64>() {
                if value.is_finite() && value > 0.0 {
                    tagged = value;
                }
            }
        } else if let Some(rest) = trimmed.strip_prefix("#EXTINF:") {
            let num = rest.split(',').next().unwrap_or("").trim();
            if let Ok(value) = num.parse::<f64>() {
                if value.is_finite() && value > 0.0 {
                    extinf += value;
                }
            }
        }
    }
    tagged.max(extinf)
}

/// Rewrite ffmpeg's relative `seg_XXXXX.ts` lines into authenticated API URLs.
/// Unknown or traversal URIs are dropped so a hostile playlist cannot escape
/// the cache directory.
pub fn rewrite_playlist(raw: &str, encoded_path: &str, complete: bool) -> Result<String, String> {
    let duration = playlist_duration_secs(raw);
    let mut out = String::with_capacity(raw.len() + 96);
    let mut saw_segment = false;
    let mut has_endlist = false;
    let mut wrote_extm3u = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            out.push('\n');
            continue;
        }
        if trimmed.starts_with('#') {
            if trimmed == "#EXTM3U" && !wrote_extm3u {
                wrote_extm3u = true;
                out.push_str("#EXTM3U\n");
                if duration > 0.0 {
                    out.push_str(&format!("#EXT-X-XGRASS-DURATION:{duration:.3}\n"));
                }
                continue;
            }
            if trimmed.starts_with("#EXT-X-XGRASS-DURATION:") {
                continue;
            }
            if complete && trimmed.starts_with("#EXT-X-PLAYLIST-TYPE:") {
                out.push_str("#EXT-X-PLAYLIST-TYPE:VOD\n");
                continue;
            }
            if trimmed == "#EXT-X-ENDLIST" {
                has_endlist = true;
            }
            if trimmed.starts_with("#EXT-X-MAP") {
                return Err("unexpected media initialization map".into());
            }
            out.push_str(trimmed);
            out.push('\n');
            continue;
        }
        if !is_hls_segment_name(trimmed) {
            return Err("unexpected playlist URI".into());
        }
        saw_segment = true;
        out.push_str("/api/attachment/hls/seg?path=");
        out.push_str(encoded_path);
        out.push_str("&name=");
        out.push_str(trimmed);
        out.push('\n');
    }
    if !saw_segment {
        return Err("playlist has no segments yet".into());
    }
    if complete && !has_endlist {
        out.push_str("#EXT-X-ENDLIST\n");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_extensions_skip_the_video_encoder() {
        assert!(source_is_audio(Path::new("song.mp3")));
        assert!(source_is_audio(Path::new("C:\\\\a\\\\note.m4a")));
        assert!(!source_is_audio(Path::new("clip.mp4")));
        assert!(!source_is_audio(Path::new("photo.png")));
    }

    #[test]
    fn audio_skips_copy_and_goes_straight_to_aac() {
        assert!(!copy_first(Path::new("song.mp3")));
        assert!(!copy_first(Path::new("note.wav")));
        assert!(copy_first(Path::new("clip.mp4")));
    }

    #[test]
    fn segment_names_are_strict() {
        assert!(is_hls_segment_name("seg_00000.ts"));
        assert!(is_hls_segment_name("seg_00042.ts"));
        assert_eq!("seg_00000.ts".len(), 12);
        assert!(!is_hls_segment_name("seg_0000.ts"));
        assert!(!is_hls_segment_name("seg_000000.ts"));
        assert!(!is_hls_segment_name("../seg_00000.ts"));
        assert!(!is_hls_segment_name("seg_00000.m4s"));
        assert!(!is_hls_segment_name("init.mp4"));
    }

    #[test]
    fn playlist_rewrites_only_safe_segment_names() {
        let raw = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:2\n#EXTINF:2.0,\nseg_00000.ts\n#EXTINF:2.0,\nseg_00001.ts\n";
        let out = rewrite_playlist(raw, "C%3A/work/clip.mp4", true).unwrap();
        assert!(out.contains("/api/attachment/hls/seg?path=C%3A/work/clip.mp4&name=seg_00000.ts"));
        assert!(out.contains("name=seg_00001.ts"));
        assert!(out.contains("#EXT-X-ENDLIST"));
        assert!(out.contains("#EXT-X-XGRASS-DURATION:4.000"));
        assert!(!out.lines().any(|line| line == "seg_00000.ts"));
    }

    #[test]
    fn incomplete_event_playlist_still_exposes_packaged_duration() {
        let raw = "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:EVENT\n#EXTINF:2.0,\nseg_00000.ts\n#EXTINF:1.5,\nseg_00001.ts\n";
        let out = rewrite_playlist(raw, "clip.mp4", false).unwrap();
        assert!(out.contains("#EXT-X-XGRASS-DURATION:3.500"));
        assert!(out.contains("#EXT-X-PLAYLIST-TYPE:EVENT"));
        assert!(!out.contains("#EXT-X-ENDLIST"));
        assert_eq!(playlist_duration_secs(&out), 3.5);
    }

    #[test]
    fn complete_event_playlist_becomes_vod() {
        let raw = "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:EVENT\n#EXTINF:2.0,\nseg_00000.ts\n";
        let out = rewrite_playlist(raw, "clip.mp4", true).unwrap();
        assert!(out.contains("#EXT-X-PLAYLIST-TYPE:VOD"));
        assert!(!out.contains("#EXT-X-PLAYLIST-TYPE:EVENT"));
        assert!(out.contains("#EXT-X-ENDLIST"));
    }

    #[test]
    fn playlist_rejects_traversal_uris() {
        let raw = "#EXTM3U\n#EXTINF:2.0,\n../secret.ts\n";
        assert!(rewrite_playlist(raw, "p", false).is_err());
        let mapped = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2.0,\nseg_00000.ts\n";
        assert!(rewrite_playlist(mapped, "p", false).is_err());
    }

    #[test]
    fn path_encoding_matches_uri_component() {
        assert_eq!(
            encode_hls_path("C:\\work\\a b.mp4"),
            "C%3A%2Fwork%2Fa%20b.mp4"
        );
        assert_eq!(encode_hls_path("/tmp/clip.mp4"), "%2Ftmp%2Fclip.mp4");
    }
}
