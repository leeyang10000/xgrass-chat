//! Native microphone capture for composer dictation.
//!
//! The webview never sees `getUserMedia` / MediaRecorder / Web Speech. CoreAudio,
//! WASAPI, or ALSA feeds PCM in the GUI process (TCC / OS permission belongs
//! here, not the sidecar). Stop returns little-endian f32 mono at 16 kHz for
//! `POST /api/asr/stream` (VAD-segmented) and `POST /api/asr/transcribe`.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use base64::Engine as _;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig, SupportedStreamConfig};
use serde::Serialize;
use tauri::State;

const TARGET_SAMPLE_RATE: u32 = 16_000;
const MAX_SECONDS: u32 = 60;

enum Cmd {
    Stop,
    Cancel,
}

/// The cpal stream is `!Send` on macOS, so it stays on this worker thread.
struct Session {
    cmd: Sender<Cmd>,
    result: Receiver<Result<(), String>>,
    join: JoinHandle<()>,
    samples: Arc<Mutex<Vec<f32>>>,
    cursor: Arc<Mutex<usize>>,
    error: Arc<Mutex<Option<String>>>,
    sample_rate: u32,
}

pub struct Dictation {
    session: Mutex<Option<Session>>,
}

struct Live {
    _stream: cpal::Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    error: Arc<Mutex<Option<String>>>,
    sample_rate: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationClip {
    pub pcm_base64: String,
    pub sample_rate: u32,
}

impl Default for Dictation {
    fn default() -> Self {
        Self {
            session: Mutex::new(None),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn push_mono(input: &[f32], channels: usize, dest: &Arc<Mutex<Vec<f32>>>, max_len: usize) {
    let mut samples = lock(dest);
    if samples.len() >= max_len {
        return;
    }
    if channels <= 1 {
        let take = (max_len - samples.len()).min(input.len());
        samples.extend_from_slice(&input[..take]);
        return;
    }
    for frame in input.chunks(channels) {
        if samples.len() >= max_len {
            break;
        }
        samples.push(frame.iter().sum::<f32>() / channels as f32);
    }
}

fn push_converted<T, F>(
    input: &[T],
    channels: usize,
    dest: &Arc<Mutex<Vec<f32>>>,
    max_len: usize,
    to_f32: F,
) where
    T: Copy,
    F: Fn(T) -> f32,
{
    let mut converted = Vec::with_capacity(input.len());
    converted.extend(input.iter().copied().map(to_f32));
    push_mono(&converted, channels, dest, max_len);
}

fn resample_linear(samples: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    let from_rate = from_rate.max(1);
    let to_rate = to_rate.max(1);
    if samples.is_empty() || from_rate == to_rate {
        return samples.to_vec();
    }
    let ratio = from_rate as f64 / to_rate as f64;
    let out_len = ((samples.len() as f64) / ratio).round().max(1.0) as usize;
    let last = samples.len().saturating_sub(1);
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = i as f64 * ratio;
        let idx = src.floor() as usize;
        let frac = (src - idx as f64) as f32;
        let a = samples[idx.min(last)];
        let b = samples[(idx + 1).min(last)];
        out.push(a + (b - a) * frac);
    }
    out
}

fn encode_pcm_f32_le_base64(samples: &[f32]) -> String {
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for &sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn clip_to_max_seconds(samples: Vec<f32>, sample_rate: u32) -> Vec<f32> {
    let max = (sample_rate.max(1) as usize).saturating_mul(MAX_SECONDS as usize);
    if samples.len() > max {
        samples[..max].to_vec()
    } else {
        samples
    }
}

fn open_stream(
    device: &cpal::Device,
    config: &SupportedStreamConfig,
    samples: Arc<Mutex<Vec<f32>>>,
    error: Arc<Mutex<Option<String>>>,
    max_len: usize,
) -> Result<cpal::Stream, String> {
    let channels = config.channels().max(1) as usize;
    let stream_config: StreamConfig = config.clone().into();
    let err_fn = {
        let error = error.clone();
        move |err: cpal::StreamError| {
            *lock(&error) = Some(err.to_string());
            eprintln!("dictation stream error: {err}");
        }
    };
    let stream = match config.sample_format() {
        SampleFormat::F32 => {
            let samples = samples.clone();
            device.build_input_stream(
                &stream_config,
                move |data: &[f32], _| push_mono(data, channels, &samples, max_len),
                err_fn,
                None,
            )
        }
        SampleFormat::I16 => {
            let samples = samples.clone();
            device.build_input_stream(
                &stream_config,
                move |data: &[i16], _| {
                    push_converted(data, channels, &samples, max_len, |s| s as f32 / 32768.0)
                },
                err_fn,
                None,
            )
        }
        SampleFormat::I32 => {
            let samples = samples.clone();
            device.build_input_stream(
                &stream_config,
                move |data: &[i32], _| {
                    push_converted(data, channels, &samples, max_len, |s| {
                        s as f32 / 2_147_483_648.0
                    })
                },
                err_fn,
                None,
            )
        }
        SampleFormat::U16 => {
            let samples = samples.clone();
            device.build_input_stream(
                &stream_config,
                move |data: &[u16], _| {
                    push_converted(data, channels, &samples, max_len, |s| {
                        (s as f32 / 32768.0) - 1.0
                    })
                },
                err_fn,
                None,
            )
        }
        SampleFormat::F64 => {
            let samples = samples.clone();
            device.build_input_stream(
                &stream_config,
                move |data: &[f64], _| {
                    push_converted(data, channels, &samples, max_len, |s| s as f32)
                },
                err_fn,
                None,
            )
        }
        other => {
            return Err(format!("unsupported microphone sample format: {other:?}"));
        }
    }
    .map_err(|err| format!("failed to open microphone: {err}"))?;
    stream
        .play()
        .map_err(|err| format!("failed to start microphone: {err}"))?;
    Ok(stream)
}

fn take_session(state: &Dictation) -> Option<Session> {
    lock(&state.session).take()
}

fn start_live() -> Result<Live, String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "no microphone is available".to_string())?;
    let config = device
        .default_input_config()
        .map_err(|err| format!("failed to open microphone: {err}"))?;
    let sample_rate = config.sample_rate().0.max(1);
    let max_len = (sample_rate as usize).saturating_mul(MAX_SECONDS as usize);
    let samples = Arc::new(Mutex::new(Vec::with_capacity(sample_rate as usize)));
    let error = Arc::new(Mutex::new(None));
    let stream = open_stream(&device, &config, samples.clone(), error.clone(), max_len)?;
    Ok(Live {
        _stream: stream,
        samples,
        error,
        sample_rate,
    })
}

fn drain_clip(
    samples: &Arc<Mutex<Vec<f32>>>,
    cursor: &Arc<Mutex<usize>>,
    error: &Arc<Mutex<Option<String>>>,
    sample_rate: u32,
    final_take: bool,
) -> Result<DictationClip, String> {
    if let Some(error) = lock(error).clone() {
        if lock(samples).is_empty() {
            return Err(format!("failed to open microphone: {error}"));
        }
    }
    let captured = lock(samples);
    let mut offset = lock(cursor);
    let start = (*offset).min(captured.len());
    let slice = captured[start..].to_vec();
    *offset = captured.len();
    drop(offset);
    drop(captured);
    if slice.is_empty() {
        if final_take && start == 0 {
            return Err("empty recording".to_string());
        }
        return Ok(DictationClip {
            pcm_base64: String::new(),
            sample_rate: TARGET_SAMPLE_RATE,
        });
    }
    let clipped = clip_to_max_seconds(slice, sample_rate);
    let samples = resample_linear(&clipped, sample_rate, TARGET_SAMPLE_RATE);
    Ok(DictationClip {
        pcm_base64: encode_pcm_f32_le_base64(&samples),
        sample_rate: TARGET_SAMPLE_RATE,
    })
}

struct Ready {
    samples: Arc<Mutex<Vec<f32>>>,
    error: Arc<Mutex<Option<String>>>,
    sample_rate: u32,
}

fn spawn_capture() -> Result<Session, String> {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::sync_channel(1);
    let (result_tx, result_rx) = mpsc::sync_channel(1);
    let join = std::thread::Builder::new()
        .name("xgrass-dictation".into())
        .spawn(move || {
            let live = match start_live() {
                Ok(live) => {
                    let _ = ready_tx.send(Ok(Ready {
                        samples: live.samples.clone(),
                        error: live.error.clone(),
                        sample_rate: live.sample_rate,
                    }));
                    live
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                    return;
                }
            };
            match cmd_rx.recv() {
                Ok(Cmd::Stop) | Err(_) => {
                    drop(live);
                    let _ = result_tx.send(Ok(()));
                }
                Ok(Cmd::Cancel) => drop(live),
            }
        })
        .map_err(|err| format!("failed to start microphone: {err}"))?;
    match ready_rx.recv() {
        Ok(Ok(ready)) => Ok(Session {
            cmd: cmd_tx,
            result: result_rx,
            join,
            samples: ready.samples,
            cursor: Arc::new(Mutex::new(0)),
            error: ready.error,
            sample_rate: ready.sample_rate,
        }),
        Ok(Err(error)) => {
            let _ = join.join();
            Err(error)
        }
        Err(error) => {
            let _ = join.join();
            Err(error.to_string())
        }
    }
}

fn cancel_session(session: Session) {
    let _ = session.cmd.send(Cmd::Cancel);
    let _ = session.join.join();
}

#[tauri::command]
pub fn dictation_start(state: State<'_, Dictation>) -> Result<(), String> {
    if let Some(previous) = take_session(&state) {
        cancel_session(previous);
    }
    let session = spawn_capture()?;
    *lock(&state.session) = Some(session);
    Ok(())
}

#[tauri::command]
pub fn dictation_take(state: State<'_, Dictation>) -> Result<DictationClip, String> {
    let session = lock(&state.session);
    let session = session
        .as_ref()
        .ok_or_else(|| "no dictation session".to_string())?;
    drain_clip(
        &session.samples,
        &session.cursor,
        &session.error,
        session.sample_rate,
        false,
    )
}

#[tauri::command]
pub fn dictation_stop(state: State<'_, Dictation>) -> Result<DictationClip, String> {
    let session = take_session(&state).ok_or_else(|| "no dictation session".to_string())?;
    let _ = session.cmd.send(Cmd::Stop);
    session
        .result
        .recv()
        .map_err(|_| "no dictation session".to_string())??;
    let _ = session.join.join();
    drain_clip(
        &session.samples,
        &session.cursor,
        &session.error,
        session.sample_rate,
        true,
    )
}

#[tauri::command]
pub fn dictation_cancel(state: State<'_, Dictation>) -> Result<(), String> {
    if let Some(session) = take_session(&state) {
        cancel_session(session);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        clip_to_max_seconds, encode_pcm_f32_le_base64, resample_linear, TARGET_SAMPLE_RATE,
    };

    #[test]
    fn mixes_interleaved_stereo_to_mono() {
        let dest = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        super::push_mono(&[1.0, -1.0, 0.5, 0.5], 2, &dest, 16);
        assert_eq!(*dest.lock().unwrap(), vec![0.0, 0.5]);
        dest.lock().unwrap().clear();
        super::push_mono(&[0.25, -0.5], 1, &dest, 16);
        assert_eq!(*dest.lock().unwrap(), vec![0.25, -0.5]);
    }

    #[test]
    fn resamples_and_encodes_little_endian_f32() {
        let down = resample_linear(&[0.0, 1.0, 0.0, -1.0], 4, 2);
        assert_eq!(down.len(), 2);
        assert!((down[0] - 0.0).abs() < f32::EPSILON);
        let encoded = encode_pcm_f32_le_base64(&[1.0, -1.0]);
        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, encoded)
            .expect("base64");
        assert_eq!(bytes.len(), 8);
        assert_eq!(f32::from_le_bytes(bytes[0..4].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_le_bytes(bytes[4..8].try_into().unwrap()), -1.0);
        let clipped = clip_to_max_seconds(vec![1.0, 2.0, 3.0, 4.0], 2);
        assert_eq!(clipped.len(), 4.min(2 * 60));
        assert_eq!(TARGET_SAMPLE_RATE, 16_000);
    }
}
