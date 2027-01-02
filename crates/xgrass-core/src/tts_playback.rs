//! Play mili-tts WAV through the host's default output device (CoreAudio /
//! WASAPI / ALSA). The webview never sees this audio.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::sync::mpsc::RecvTimeoutError;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::time::Duration;

pub struct TtsPlayback {
    tx: Mutex<Option<Sender<Cmd>>>,
    epoch: Arc<AtomicU64>,
}

enum Cmd {
    Play {
        wav: Vec<u8>,
        epoch: u64,
        ack: SyncSender<Result<(), String>>,
    },
    Stop,
}

impl TtsPlayback {
    pub fn new() -> Self {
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
        }
    }

    pub fn play_wav(&self, wav: &[u8]) -> Result<(), String> {
        if wav.len() < 44 {
            return Err("tts clip is empty".into());
        }
        let epoch = self.epoch.fetch_add(1, Ordering::SeqCst) + 1;
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        send(
            &self.tx,
            Cmd::Play {
                wav: wav.to_vec(),
                epoch,
                ack: ack_tx,
            },
        )?;
        ack_rx
            .recv()
            .unwrap_or_else(|_| Err("tts playback thread exited".into()))
    }

    pub fn stop(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        let _ = send(&self.tx, Cmd::Stop);
    }
}

fn send(tx: &Mutex<Option<Sender<Cmd>>>, cmd: Cmd) -> Result<(), String> {
    let guard = tx.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(sender) = guard.as_ref() else {
        return Err("tts playback is unavailable".into());
    };
    sender
        .send(cmd)
        .map_err(|_| "tts playback thread exited".to_string())
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn worker(rx: Receiver<Cmd>, _epoch: Arc<AtomicU64>) {
    while let Ok(cmd) = rx.recv() {
        if let Cmd::Play { ack, .. } = cmd {
            let _ = ack.send(Ok(()));
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn worker(rx: Receiver<Cmd>, epoch: Arc<AtomicU64>) {
    let mut pending: Option<(Vec<u8>, u64, SyncSender<Result<(), String>>)> = None;
    loop {
        let (wav, play_epoch, ack) = match pending.take() {
            Some(next) => next,
            None => match rx.recv() {
                Ok(Cmd::Play { wav, epoch, ack }) => (wav, epoch, ack),
                Ok(Cmd::Stop) => continue,
                Err(_) => return,
            },
        };
        if play_epoch != epoch.load(Ordering::SeqCst) {
            let _ = ack.send(Ok(()));
            continue;
        }
        let live = match start_output(&wav) {
            Ok(live) => {
                let _ = ack.send(Ok(()));
                live
            }
            Err(error) => {
                tracing::warn!(%error, "tts system playback failed");
                let _ = ack.send(Err(error));
                continue;
            }
        };
        loop {
            if play_epoch != epoch.load(Ordering::SeqCst) {
                break;
            }
            match rx.recv_timeout(Duration::from_millis(20)) {
                Ok(Cmd::Stop) => break,
                Ok(Cmd::Play {
                    wav: next,
                    epoch: next_epoch,
                    ack: next_ack,
                }) => {
                    pending = Some((next, next_epoch, next_ack));
                    break;
                }
                Err(RecvTimeoutError::Timeout) if live.is_done() => {
                    std::thread::sleep(Duration::from_millis(40));
                    break;
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => continue,
            }
        }
        drop(live);
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct Live {
    _stream: cpal::Stream,
    done: Arc<AtomicBool>,
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl Live {
    fn is_done(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn start_output(wav: &[u8]) -> Result<Live, String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{SampleFormat, StreamConfig};

    let (pcm, src_rate) = xgrass_onnx::decode_wav(wav)?;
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
    let samples = Arc::new(xgrass_onnx::resample_linear(&pcm, src_rate, dst_rate));
    let channels = supported.channels().max(1) as usize;
    let cursor = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let config: StreamConfig = supported.clone().into();
    let err_fn = |error: cpal::StreamError| {
        tracing::warn!(%error, "tts output stream error");
    };
    let stream = match supported.sample_format() {
        SampleFormat::F32 => device.build_output_stream(
            &config,
            {
                let samples = samples.clone();
                let cursor = cursor.clone();
                let done = done.clone();
                move |data: &mut [f32], _| {
                    write_frames(data, channels, &samples, &cursor, &done, |sample| sample);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            &config,
            {
                let samples = samples.clone();
                let cursor = cursor.clone();
                let done = done.clone();
                move |data: &mut [i16], _| {
                    write_frames(data, channels, &samples, &cursor, &done, |sample| {
                        (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16
                    });
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I32 => device.build_output_stream(
            &config,
            {
                let samples = samples.clone();
                let cursor = cursor.clone();
                let done = done.clone();
                move |data: &mut [i32], _| {
                    write_frames(data, channels, &samples, &cursor, &done, |sample| {
                        (sample.clamp(-1.0, 1.0) * i32::MAX as f32).round() as i32
                    });
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            &config,
            {
                let samples = samples.clone();
                let cursor = cursor.clone();
                let done = done.clone();
                move |data: &mut [u16], _| {
                    write_frames(data, channels, &samples, &cursor, &done, |sample| {
                        ((sample.clamp(-1.0, 1.0) + 1.0) * 32767.5).round() as u16
                    });
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::F64 => device.build_output_stream(
            &config,
            {
                let samples = samples.clone();
                let cursor = cursor.clone();
                let done = done.clone();
                move |data: &mut [f64], _| {
                    write_frames(data, channels, &samples, &cursor, &done, |sample| {
                        f64::from(sample)
                    });
                }
            },
            err_fn,
            None,
        ),
        other => {
            return Err(format!(
                "unsupported audio output sample format: {other:?}"
            ))
        }
    }
    .map_err(|error| format!("failed to open audio output: {error}"))?;
    stream
        .play()
        .map_err(|error| format!("failed to start audio output: {error}"))?;
    Ok(Live {
        _stream: stream,
        done,
    })
}

#[cfg_attr(
    any(target_os = "android", target_os = "ios"),
    allow(dead_code)
)]
fn write_frames<T: Copy>(
    output: &mut [T],
    channels: usize,
    samples: &[f32],
    cursor: &AtomicUsize,
    done: &AtomicBool,
    to_sample: impl Fn(f32) -> T,
) {
    let channels = channels.max(1);
    let mut index = cursor.load(Ordering::Relaxed);
    for frame in output.chunks_mut(channels) {
        let value = if index < samples.len() {
            let sample = samples[index];
            index += 1;
            to_sample(sample)
        } else {
            to_sample(0.0)
        };
        for slot in frame.iter_mut() {
            *slot = value;
        }
    }
    cursor.store(index, Ordering::Relaxed);
    if index >= samples.len() {
        done.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::write_frames;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[test]
    fn duplicates_mono_across_output_channels() {
        let cursor = AtomicUsize::new(0);
        let done = AtomicBool::new(false);
        let mut out = [0.0f32; 6];
        write_frames(&mut out, 2, &[0.5, -0.5, 1.0], &cursor, &done, |sample| {
            sample
        });
        assert_eq!(out, [0.5, 0.5, -0.5, -0.5, 1.0, 1.0]);
        assert!(done.load(Ordering::Relaxed));
    }
}
