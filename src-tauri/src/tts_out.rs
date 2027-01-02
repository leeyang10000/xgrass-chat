//! Play mili-tts clips through the GUI process default output device.
//!
//! Pipeline: encoded bytes → Symphonia (demux + decode to PCM) → lock-free
//! ring → cpal output callback. The webview never sees this stream.
//!
//! The cpal `Stream` stays on this worker (`!Send` on macOS), matching
//! dictation capture. Symphonia does not talk to the sound card.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use rtrb::{Consumer, RingBuffer};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use tauri::{Emitter, Manager, State};

/// Carries the new interrupt count after system sleep, wake or screen lock.
const INTERRUPTED_EVENT: &str = "tts-interrupted";

pub struct TtsOut {
    tx: Mutex<Option<Sender<Cmd>>>,
    epoch: Arc<AtomicU64>,
    interrupts: AtomicU64,
}

enum Cmd {
    Play {
        wav: Vec<u8>,
        epoch: u64,
        ack: SyncSender<Result<(), String>>,
    },
    Enqueue {
        wav: Vec<u8>,
        epoch: u64,
        ack: SyncSender<Result<(), String>>,
    },
    Finish {
        epoch: u64,
    },
    Stop,
}

struct BytesSource {
    cursor: Cursor<Vec<u8>>,
}

impl Read for BytesSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.cursor.read(buf)
    }
}

impl Seek for BytesSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.cursor.seek(pos)
    }
}

impl MediaSource for BytesSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.cursor.get_ref().len() as u64)
    }
}

impl Default for TtsOut {
    fn default() -> Self {
        Self::new()
    }
}

impl TtsOut {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let epoch = Arc::new(AtomicU64::new(0));
        let worker_epoch = epoch.clone();
        let spawned = std::thread::Builder::new()
            .name("xgrass-tts-out".into())
            .spawn(move || worker(rx, worker_epoch))
            .is_ok();
        Self {
            tx: Mutex::new(if spawned { Some(tx) } else { None }),
            epoch,
            interrupts: AtomicU64::new(0),
        }
    }

    fn stop(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        let _ = send_cmd(self, Cmd::Stop);
    }

    /// End playback for good; clips requested before this are refused.
    fn interrupt(&self) -> u64 {
        let count = self.interrupts.fetch_add(1, Ordering::SeqCst) + 1;
        self.stop();
        count
    }

    /// Claim a new epoch unless the system interrupted since `seen`.
    fn begin(&self, seen: Option<u64>) -> Option<u64> {
        let stale = || seen.is_some_and(|seen| seen != self.interrupts.load(Ordering::SeqCst));
        if stale() {
            return None;
        }
        // Bump before the second check: `interrupt` bumps in the opposite
        // order, so a racing interrupt either shows here or voids this epoch.
        let epoch = self.epoch.fetch_add(1, Ordering::SeqCst) + 1;
        (!stale()).then_some(epoch)
    }
}

/// Stop playback when the machine sleeps or locks, and tell the webview.
pub fn watch_system(app: &tauri::AppHandle) {
    let handle = app.clone();
    crate::system_suspend::watch(app, move || {
        if let Some(state) = handle.try_state::<TtsOut>() {
            let count = state.interrupt();
            let _ = handle.emit(INTERRUPTED_EVENT, count);
        }
    });
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[tauri::command]
pub fn tts_interrupts(state: State<'_, TtsOut>) -> u64 {
    state.interrupts.load(Ordering::SeqCst)
}

/// Resolves to `false` when the system interrupted since `interrupts` was read.
#[tauri::command]
pub async fn tts_play(
    state: State<'_, TtsOut>,
    data: String,
    interrupts: Option<u64>,
) -> Result<bool, String> {
    let wav = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data.trim())
        .map_err(|error| format!("tts clip is not valid base64: {error}"))?;
    if wav.len() < 16 {
        return Err("tts clip is empty".into());
    }
    let Some(epoch) = state.begin(interrupts) else {
        return Ok(false);
    };
    let (ack_tx, ack_rx) = mpsc::sync_channel(1);
    send_cmd(
        &state,
        Cmd::Play {
            wav,
            epoch,
            ack: ack_tx,
        },
    )?;
    wait_ack(ack_rx).await?;
    Ok(true)
}

#[tauri::command]
pub async fn tts_enqueue(state: State<'_, TtsOut>, data: String) -> Result<(), String> {
    let wav = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data.trim())
        .map_err(|error| format!("tts clip is not valid base64: {error}"))?;
    if wav.len() < 16 {
        return Err("tts clip is empty".into());
    }
    let epoch = state.epoch.load(Ordering::SeqCst);
    if epoch == 0 {
        return tts_play(state, data, None).await.map(|_| ());
    }
    let (ack_tx, ack_rx) = mpsc::sync_channel(1);
    send_cmd(
        &state,
        Cmd::Enqueue {
            wav,
            epoch,
            ack: ack_tx,
        },
    )?;
    wait_ack(ack_rx).await
}

async fn wait_ack(ack_rx: std::sync::mpsc::Receiver<Result<(), String>>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        ack_rx
            .recv()
            .unwrap_or_else(|_| Err("tts playback thread exited".into()))
    })
    .await
    .unwrap_or_else(|_| Err("tts playback thread exited".into()))
}

#[tauri::command]
pub async fn tts_finish(state: State<'_, TtsOut>) -> Result<(), String> {
    let epoch = state.epoch.load(Ordering::SeqCst);
    let _ = send_cmd(&state, Cmd::Finish { epoch });
    Ok(())
}

#[tauri::command]
pub async fn tts_stop(state: State<'_, TtsOut>) -> Result<(), String> {
    state.stop();
    Ok(())
}

fn send_cmd(state: &TtsOut, cmd: Cmd) -> Result<(), String> {
    let guard = lock(&state.tx);
    let sender = guard
        .as_ref()
        .ok_or_else(|| "tts playback is unavailable".to_string())?;
    sender
        .send(cmd)
        .map_err(|_| "tts playback thread exited".to_string())
}

fn worker(rx: Receiver<Cmd>, epoch: Arc<AtomicU64>) {
    let mut pending: Option<(Vec<u8>, u64, SyncSender<Result<(), String>>)> = None;
    loop {
        let (wav, play_epoch, ack) = match pending.take() {
            Some(next) => next,
            None => match rx.recv() {
                Ok(Cmd::Play { wav, epoch, ack }) => (wav, epoch, ack),
                Ok(Cmd::Enqueue { ack, .. }) => {
                    let _ = ack.send(Ok(()));
                    continue;
                }
                Ok(Cmd::Finish { .. } | Cmd::Stop) => continue,
                Err(_) => return,
            },
        };
        if play_epoch != epoch.load(Ordering::SeqCst) {
            let _ = ack.send(Ok(()));
            continue;
        }
        match play_until(&rx, &epoch, wav, play_epoch, ack) {
            PlayOutcome::Continue { next } => pending = next,
            PlayOutcome::Exit => return,
        }
    }
}

enum PlayOutcome {
    Continue {
        next: Option<(Vec<u8>, u64, SyncSender<Result<(), String>>)>,
    },
    Exit,
}

fn play_until(
    rx: &Receiver<Cmd>,
    epoch: &Arc<AtomicU64>,
    wav: Vec<u8>,
    play_epoch: u64,
    ack: SyncSender<Result<(), String>>,
) -> PlayOutcome {
    let mut live = match start_output(wav) {
        Ok(live) => {
            let _ = ack.send(Ok(()));
            live
        }
        Err(error) => {
            eprintln!("tts system playback failed: {error}");
            let _ = ack.send(Err(error));
            return PlayOutcome::Continue { next: None };
        }
    };
    loop {
        if play_epoch != epoch.load(Ordering::SeqCst) {
            break;
        }
        match wait_cmd(rx, Duration::from_millis(20)) {
            Ok(Cmd::Stop) => break,
            Ok(Cmd::Finish {
                epoch: finish_epoch,
            }) => {
                if finish_epoch == play_epoch {
                    live.finish();
                }
            }
            Ok(Cmd::Enqueue {
                wav: next,
                epoch: next_epoch,
                ack: next_ack,
            }) => {
                if next_epoch == play_epoch {
                    let _ = next_ack.send(live.enqueue(next, epoch, play_epoch));
                } else {
                    let _ = next_ack.send(Ok(()));
                }
            }
            Ok(Cmd::Play {
                wav: next,
                epoch: next_epoch,
                ack: next_ack,
            }) => {
                drop(live);
                return PlayOutcome::Continue {
                    next: Some((next, next_epoch, next_ack)),
                };
            }
            Err(RecvTimeoutError::Timeout) if live.is_done() => {
                match wait_cmd(rx, Duration::from_millis(280)) {
                    Ok(Cmd::Play {
                        wav: next,
                        epoch: next_epoch,
                        ack: next_ack,
                    }) => {
                        drop(live);
                        return PlayOutcome::Continue {
                            next: Some((next, next_epoch, next_ack)),
                        };
                    }
                    Ok(Cmd::Enqueue {
                        wav: next,
                        epoch: next_epoch,
                        ack: next_ack,
                    }) => {
                        drop(live);
                        return PlayOutcome::Continue {
                            next: Some((next, next_epoch, next_ack)),
                        };
                    }
                    Ok(Cmd::Finish { .. } | Cmd::Stop) | Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return PlayOutcome::Exit,
                }
            }
            Err(RecvTimeoutError::Disconnected) => return PlayOutcome::Exit,
            Err(RecvTimeoutError::Timeout) => continue,
        }
    }
    drop(live);
    PlayOutcome::Continue { next: None }
}

fn wait_cmd(rx: &Receiver<Cmd>, timeout: Duration) -> Result<Cmd, RecvTimeoutError> {
    #[cfg(target_os = "macos")]
    {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            match rx.try_recv() {
                Ok(cmd) => return Ok(cmd),
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err(RecvTimeoutError::Disconnected)
                }
                Err(mpsc::TryRecvError::Empty) => {
                    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                    if remaining.is_zero() {
                        return Err(RecvTimeoutError::Timeout);
                    }
                    let _ = core_foundation::runloop::CFRunLoop::run_in_mode(
                        unsafe { core_foundation::runloop::kCFRunLoopDefaultMode },
                        remaining.min(Duration::from_millis(20)),
                        false,
                    );
                }
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        rx.recv_timeout(timeout)
    }
}

struct Live {
    _stream: cpal::Stream,
    producer: rtrb::Producer<f32>,
    done: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    dst_rate: u32,
}

impl Live {
    fn is_done(&self) -> bool {
        self.finished.load(Ordering::Relaxed) && self.done.load(Ordering::Relaxed)
    }

    fn finish(&self) {
        self.finished.store(true, Ordering::Relaxed);
    }

    fn enqueue(&mut self, wav: Vec<u8>, epoch: &AtomicU64, play_epoch: u64) -> Result<(), String> {
        let (pcm, src_rate) = decode_pcm(wav)?;
        let samples = resample_linear(&pcm, src_rate, self.dst_rate);
        for sample in samples {
            while self.producer.push(sample).is_err() {
                if self.done.load(Ordering::Relaxed) || play_epoch != epoch.load(Ordering::SeqCst) {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Ok(())
    }
}

fn start_output(bytes: Vec<u8>) -> Result<Live, String> {
    let (pcm, src_rate) = decode_pcm(bytes)?;
    if pcm.is_empty() {
        return Err("tts clip has no samples".into());
    }
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no audio output device".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|error| format!("failed to open audio output: {error}"))?;
    let dst_rate = supported.sample_rate().0.max(1);
    let samples = resample_linear(&pcm, src_rate, dst_rate);
    if samples.is_empty() {
        return Err("tts clip has no samples after resample".into());
    }
    let headroom = (dst_rate as usize).saturating_mul(20).max(4096);
    let (mut producer, consumer) = RingBuffer::<f32>::new(samples.len().saturating_add(headroom));
    for sample in samples {
        producer
            .push(sample)
            .map_err(|_| "tts ring buffer overflow".to_string())?;
    }
    let channels = supported.channels().max(1) as usize;
    let done = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    let config: StreamConfig = supported.clone().into();
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build_output_stream(
            &device,
            &config,
            consumer,
            done.clone(),
            finished.clone(),
            channels,
            |sample| sample,
        )?,
        SampleFormat::I16 => build_output_stream(
            &device,
            &config,
            consumer,
            done.clone(),
            finished.clone(),
            channels,
            |sample| (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16,
        )?,
        SampleFormat::I32 => build_output_stream(
            &device,
            &config,
            consumer,
            done.clone(),
            finished.clone(),
            channels,
            |sample| (sample.clamp(-1.0, 1.0) * i32::MAX as f32).round() as i32,
        )?,
        SampleFormat::U16 => build_output_stream(
            &device,
            &config,
            consumer,
            done.clone(),
            finished.clone(),
            channels,
            |sample| ((sample.clamp(-1.0, 1.0) + 1.0) * 32767.5).round() as u16,
        )?,
        SampleFormat::F64 => build_output_stream(
            &device,
            &config,
            consumer,
            done.clone(),
            finished.clone(),
            channels,
            |sample| f64::from(sample),
        )?,
        other => return Err(format!("unsupported audio output sample format: {other:?}")),
    };
    stream
        .play()
        .map_err(|error| format!("failed to start audio output: {error}"))?;
    Ok(Live {
        _stream: stream,
        producer,
        done,
        finished,
        dst_rate,
    })
}

fn build_output_stream<T, C>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut consumer: Consumer<f32>,
    done: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    channels: usize,
    convert: C,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample,
    C: Fn(f32) -> T + Send + 'static,
{
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                write_from_ring(data, channels, &mut consumer, &done, &finished, &convert);
            },
            |error| eprintln!("tts output stream error: {error}"),
            None,
        )
        .map_err(|error| format!("failed to open audio output: {error}"))
}

fn write_from_ring<T: Copy>(
    output: &mut [T],
    channels: usize,
    consumer: &mut Consumer<f32>,
    done: &AtomicBool,
    finished: &AtomicBool,
    to_sample: impl Fn(f32) -> T,
) {
    let channels = channels.max(1);
    let closed = finished.load(Ordering::Relaxed);
    for frame in output.chunks_mut(channels) {
        let sample = match consumer.pop() {
            Ok(sample) => sample,
            Err(_) => {
                if closed {
                    done.store(true, Ordering::Relaxed);
                }
                0.0
            }
        };
        let value = to_sample(sample);
        for slot in frame.iter_mut() {
            *slot = value;
        }
    }
    if closed && consumer.slots() == 0 {
        done.store(true, Ordering::Relaxed);
    }
}

/// Decode an encoded clip (WAV from mili-tts) to mono f32 PCM.
fn decode_pcm(bytes: Vec<u8>) -> Result<(Vec<f32>, u32), String> {
    let mss = MediaSourceStream::new(
        Box::new(BytesSource {
            cursor: Cursor::new(bytes),
        }),
        Default::default(),
    );
    let mut hint = Hint::new();
    hint.with_extension("wav");
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|error| format!("probe audio: {error}"))?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| "audio has no track".to_string())?
        .clone();
    let track_id = track.id;
    let sample_rate = track.codec_params.sample_rate.unwrap_or(24_000);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|error| format!("decode audio: {error}"))?;
    let mut pcm = Vec::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(symphonia::core::errors::Error::IoError(error))
                if error.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(symphonia::core::errors::Error::ResetRequired) => break,
            Err(error) => return Err(format!("read audio packet: {error}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let frames = decoded.capacity();
                let needed_samples = frames.saturating_mul(spec.channels.count());
                let recreate = sample_buf
                    .as_ref()
                    .map(|buf| buf.capacity() < needed_samples)
                    .unwrap_or(true);
                if recreate {
                    sample_buf = Some(SampleBuffer::<f32>::new(frames as u64, spec));
                }
                let buf = sample_buf.as_mut().expect("sample buffer");
                buf.copy_interleaved_ref(decoded);
                let interleaved = buf.samples();
                let channels = spec.channels.count().max(1);
                if channels <= 1 {
                    pcm.extend_from_slice(interleaved);
                } else {
                    for frame in interleaved.chunks(channels) {
                        pcm.push(frame.iter().copied().sum::<f32>() / channels as f32);
                    }
                }
            }
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(error) => return Err(format!("decode audio packet: {error}")),
        }
    }
    if pcm.is_empty() {
        return Err("audio clip has no samples".into());
    }
    Ok((pcm, sample_rate.max(1)))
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

#[cfg(test)]
mod tests {
    use super::{decode_pcm, write_from_ring, TtsOut};
    use rtrb::RingBuffer;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn encode_pcm16_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
        let rate = sample_rate.max(1);
        let mut pcm = Vec::with_capacity(samples.len() * 2);
        for &sample in samples {
            let clipped = sample.clamp(-1.0, 1.0);
            let int = (clipped * i16::MAX as f32).round() as i16;
            pcm.extend_from_slice(&int.to_le_bytes());
        }
        let data_len = pcm.len() as u32;
        let byte_rate = rate.saturating_mul(2);
        let mut out = Vec::with_capacity(44 + pcm.len());
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        out.extend_from_slice(&pcm);
        out
    }

    #[test]
    fn interrupt_voids_playback_requested_before_it() {
        let out = TtsOut::new();
        let epoch = out.begin(Some(0)).expect("fresh request plays");
        assert_eq!(out.interrupt(), 1);
        assert_ne!(out.epoch.load(Ordering::SeqCst), epoch);
        assert_eq!(out.begin(Some(0)), None);
        assert!(out.begin(Some(1)).is_some());
    }

    #[test]
    fn symphonia_decodes_pcm16_mono_wav() {
        let wav = encode_pcm16_wav(&[0.0, 0.5, -0.5], 24_000);
        let (samples, rate) = decode_pcm(wav).expect("decode");
        assert_eq!(rate, 24_000);
        assert_eq!(samples.len(), 3);
        assert!((samples[1] - 0.5).abs() < 0.01);
    }

    #[test]
    fn ring_duplicates_mono_across_output_channels() {
        let (mut producer, mut consumer) = RingBuffer::<f32>::new(8);
        for sample in [0.5, -0.5, 1.0] {
            producer.push(sample).unwrap();
        }
        drop(producer);
        let done = AtomicBool::new(false);
        let finished = AtomicBool::new(true);
        let mut out = [0.0f32; 6];
        write_from_ring(&mut out, 2, &mut consumer, &done, &finished, |sample| {
            sample
        });
        assert_eq!(out, [0.5, 0.5, -0.5, -0.5, 1.0, 1.0]);
        assert!(done.load(Ordering::Relaxed));
    }

    #[test]
    fn ring_underrun_stays_live_until_finished() {
        let (_producer, mut consumer) = RingBuffer::<f32>::new(8);
        let done = AtomicBool::new(false);
        let finished = AtomicBool::new(false);
        let mut out = [1.0f32; 2];
        write_from_ring(&mut out, 1, &mut consumer, &done, &finished, |sample| {
            sample
        });
        assert_eq!(out, [0.0, 0.0]);
        assert!(!done.load(Ordering::Relaxed));
        finished.store(true, Ordering::Relaxed);
        write_from_ring(&mut out, 1, &mut consumer, &done, &finished, |sample| {
            sample
        });
        assert!(done.load(Ordering::Relaxed));
    }
}
