//! Silero VAD (ONNX, CPU) for streaming SenseVoice.
//!
//! Supports both graphs from [snakers4/silero-vad](https://github.com/snakers4/silero-vad):
//! - v5: 512 samples @ 16 kHz plus 64-sample context, `state` `[2, 1, 128]`
//! - v4 (ModelScope `softsay/silero-vad-onnx`): 1536 samples, LSTM `h`/`c` `[2, 1, 64]`

use std::path::Path;
use std::sync::Mutex;

use ort::session::Session;
use ort::value::Tensor;

use crate::audio::resample_linear;
use crate::TARGET_SAMPLE_RATE;

pub const WINDOW_SAMPLES: usize = 512;
const V5_WINDOW_SAMPLES: usize = 512;
const V4_WINDOW_SAMPLES: usize = 1536;
const CONTEXT_SAMPLES: usize = 64;
const V5_STATE_DIMS: [usize; 3] = [2, 1, 128];
const V4_STATE_DIMS: [usize; 3] = [2, 1, 64];
const V5_STATE_SIZE: usize = 2 * 1 * 128;
const V4_STATE_SIZE: usize = 2 * 1 * 64;
const V5_INPUT_SAMPLES: usize = V5_WINDOW_SAMPLES + CONTEXT_SAMPLES;
const SAMPLE_RATE: i64 = TARGET_SAMPLE_RATE as i64;

const THRESHOLD: f32 = 0.5;
const NEG_THRESHOLD: f32 = 0.35;
const MIN_SILENCE_SAMPLES: usize = TARGET_SAMPLE_RATE as usize * 100 / 1000;
const SPEECH_PAD_SAMPLES: usize = TARGET_SAMPLE_RATE as usize * 30 / 1000;
const MIN_SPEECH_SAMPLES: usize = TARGET_SAMPLE_RATE as usize / 4;
/// Commit a finished slice while the user is still talking so the composer
/// does not wait for a pause.
const MAX_OPEN_SAMPLES: usize = TARGET_SAMPLE_RATE as usize * 2;
const MIN_PARTIAL_SAMPLES: usize = TARGET_SAMPLE_RATE as usize * 400 / 1000;
const PARTIAL_HOP_SAMPLES: usize = TARGET_SAMPLE_RATE as usize * 450 / 1000;
const ENERGY_SPEECH_RMS: f32 = 0.04;

enum VadGraph {
    V5 {
        input: String,
        state: String,
        sr: String,
    },
    V4 {
        input: String,
        h: String,
        c: String,
        sr: String,
    },
}

pub struct SileroVad {
    session: Mutex<Session>,
    graph: VadGraph,
    window_samples: usize,
}

pub struct VadState {
    h: Vec<f32>,
    c: Vec<f32>,
    context: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VadEvent {
    Start(usize),
    End(usize),
}

/// VADIterator-compatible speech cutter (sample timestamps at 16 kHz).
#[derive(Debug, Clone)]
pub struct SpeechCutter {
    triggered: bool,
    temp_end: usize,
    current_sample: usize,
    last_speech_end: usize,
    speech_start: usize,
}

impl Default for SpeechCutter {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeechCutter {
    pub fn new() -> Self {
        Self {
            triggered: false,
            temp_end: 0,
            current_sample: 0,
            last_speech_end: 0,
            speech_start: 0,
        }
    }

    pub fn speaking(&self) -> bool {
        self.triggered
    }

    pub fn speech_start(&self) -> usize {
        self.speech_start
    }

    fn restart_at(&mut self, at: usize) {
        self.triggered = true;
        self.temp_end = 0;
        self.last_speech_end = at;
        self.speech_start = at;
        self.current_sample = self.current_sample.max(at);
    }

    pub fn push_prob(&mut self, prob: f32, window: usize) -> Option<VadEvent> {
        let window = window.max(1);
        self.current_sample = self.current_sample.saturating_add(window);

        if prob >= THRESHOLD && self.temp_end != 0 {
            self.temp_end = 0;
        }
        if prob >= THRESHOLD && !self.triggered {
            self.triggered = true;
            self.speech_start = self.last_speech_end.max(
                self.current_sample
                    .saturating_sub(SPEECH_PAD_SAMPLES)
                    .saturating_sub(window),
            );
            return Some(VadEvent::Start(self.speech_start));
        }
        if prob < NEG_THRESHOLD && self.triggered {
            if self.temp_end == 0 {
                self.temp_end = self.current_sample;
            }
            if self.current_sample.saturating_sub(self.temp_end) < MIN_SILENCE_SAMPLES {
                return None;
            }
            let speech_end = self
                .temp_end
                .saturating_add(SPEECH_PAD_SAMPLES)
                .saturating_sub(window);
            self.temp_end = 0;
            self.triggered = false;
            self.last_speech_end = speech_end;
            return Some(VadEvent::End(speech_end));
        }
        None
    }
}

pub struct StreamSession {
    leftover: Vec<f32>,
    audio: Vec<f32>,
    cutter: SpeechCutter,
    vad_state: Option<VadState>,
    last_partial_at: usize,
    committed: usize,
}

#[derive(Debug, Default)]
pub struct PushResult {
    pub segments: Vec<Vec<f32>>,
    pub partial: Option<Vec<f32>>,
}

impl StreamSession {
    pub fn new() -> Self {
        Self {
            leftover: Vec::new(),
            audio: Vec::new(),
            cutter: SpeechCutter::new(),
            vad_state: None,
            last_partial_at: 0,
            committed: 0,
        }
    }

    pub fn speaking(&self) -> bool {
        self.cutter.speaking()
    }

    /// Feed PCM, run VAD windows, return finished speech slices (already 16 kHz).
    pub fn push(
        &mut self,
        vad: &SileroVad,
        samples: &[f32],
        sample_rate: u32,
        flush: bool,
    ) -> Result<PushResult, String> {
        let pcm = resample_linear(samples, sample_rate.max(1), TARGET_SAMPLE_RATE);
        let max_samples = TARGET_SAMPLE_RATE as usize * crate::MAX_AUDIO_SECS as usize;
        if self.audio.len() + pcm.len() > max_samples {
            return Err(format!("audio exceeds {} seconds", crate::MAX_AUDIO_SECS));
        }
        self.audio.extend_from_slice(&pcm);
        self.leftover.extend_from_slice(&pcm);

        let window_samples = vad.window_samples();
        let mut segments = Vec::new();
        while self.leftover.len() >= window_samples {
            let window: Vec<f32> = self.leftover.drain(..window_samples).collect();
            let state = self.vad_state.get_or_insert_with(|| vad.new_state());
            let prob = vad.infer(state, &window)?;
            let rms = window_rms(&window);
            let adj = if prob >= THRESHOLD {
                prob
            } else if rms >= ENERGY_SPEECH_RMS {
                THRESHOLD
            } else {
                prob
            };
            if let Some(VadEvent::End(end)) = self.cutter.push_prob(adj, window_samples) {
                self.push_segment(&mut segments, self.cutter.speech_start(), end);
            }
        }
        if self.cutter.speaking() {
            let start = self.cutter.speech_start();
            if self.audio.len().saturating_sub(start) >= MAX_OPEN_SAMPLES {
                self.push_segment(&mut segments, start, self.audio.len());
                self.cutter.restart_at(self.audio.len());
                self.last_partial_at = self.audio.len();
            }
        }

        let mut partial = None;
        if !flush && self.cutter.speaking() {
            let start = self.cutter.speech_start();
            let open = self.audio.len().saturating_sub(start);
            let grown = self.audio.len().saturating_sub(self.last_partial_at);
            if open >= MIN_PARTIAL_SAMPLES
                && (self.last_partial_at <= start || grown >= PARTIAL_HOP_SAMPLES)
            {
                if let Some(clip) = slice_speech(&self.audio, start, self.audio.len()) {
                    self.last_partial_at = self.audio.len();
                    partial = Some(clip);
                }
            }
        }

        if flush {
            if self.cutter.speaking() {
                self.push_segment(&mut segments, self.cutter.speech_start(), self.audio.len());
            } else if self.committed == 0 {
                self.push_segment(&mut segments, 0, self.audio.len());
            }
            self.leftover.clear();
            self.audio.clear();
            self.cutter = SpeechCutter::new();
            self.vad_state = Some(vad.new_state());
            self.last_partial_at = 0;
            self.committed = 0;
            return Ok(PushResult {
                segments,
                partial: None,
            });
        }
        Ok(PushResult { segments, partial })
    }

    fn push_segment(&mut self, segments: &mut Vec<Vec<f32>>, start: usize, end: usize) {
        let start = start.max(self.committed);
        if let Some(clip) = slice_speech(&self.audio, start, end) {
            self.committed = self.committed.max(end);
            segments.push(clip);
        }
    }
}

fn window_rms(window: &[f32]) -> f32 {
    if window.is_empty() {
        return 0.0;
    }
    let energy: f32 = window.iter().map(|sample| sample * sample).sum();
    (energy / window.len() as f32).sqrt()
}

fn slice_speech(audio: &[f32], start: usize, end: usize) -> Option<Vec<f32>> {
    let start = start.min(audio.len());
    let end = end.min(audio.len()).max(start);
    if end.saturating_sub(start) < MIN_SPEECH_SAMPLES {
        return None;
    }
    Some(audio[start..end].to_vec())
}

impl SileroVad {
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err(format!("vad file is missing: {}", path.display()));
        }
        let session = load_cpu_session(path)?;
        let names: Vec<String> = session
            .inputs
            .iter()
            .map(|input| input.name.clone())
            .collect();
        let input = pick_name(&names, &["input", "audio", "x"])
            .unwrap_or_else(|| names.first().cloned().unwrap_or_else(|| "input".into()));
        let sr = pick_name(&names, &["sr", "sample_rate", "sampling_rate"])
            .unwrap_or_else(|| "sr".into());
        let graph = if let (Some(h), Some(c)) = (
            find_exact(&names, &["h", "h0"]),
            find_exact(&names, &["c", "c0"]),
        ) {
            VadGraph::V4 { input, h, c, sr }
        } else {
            let state = pick_name(&names, &["state"]).unwrap_or_else(|| "state".into());
            VadGraph::V5 { input, state, sr }
        };
        let window_samples = match &graph {
            VadGraph::V5 { .. } => V5_WINDOW_SAMPLES,
            VadGraph::V4 { .. } => V4_WINDOW_SAMPLES,
        };
        tracing::info!(
            graph = %path.display(),
            inputs = ?names,
            window_samples,
            version = match &graph {
                VadGraph::V5 { .. } => "v5",
                VadGraph::V4 { .. } => "v4",
            },
            "loaded Silero VAD ONNX session (cpu)"
        );
        Ok(Self {
            session: Mutex::new(session),
            graph,
            window_samples,
        })
    }

    pub fn window_samples(&self) -> usize {
        self.window_samples
    }

    pub fn new_state(&self) -> VadState {
        match &self.graph {
            VadGraph::V5 { .. } => VadState {
                h: vec![0.0; V5_STATE_SIZE],
                c: Vec::new(),
                context: vec![0.0; CONTEXT_SAMPLES],
            },
            VadGraph::V4 { .. } => VadState {
                h: vec![0.0; V4_STATE_SIZE],
                c: vec![0.0; V4_STATE_SIZE],
                context: Vec::new(),
            },
        }
    }

    pub fn infer(&self, state: &mut VadState, window: &[f32]) -> Result<f32, String> {
        if window.len() != self.window_samples {
            return Err(format!(
                "Silero VAD window must be {} samples, got {}",
                self.window_samples,
                window.len()
            ));
        }
        let sr_t = sr_tensor()?;
        let mut session = self
            .session
            .lock()
            .map_err(|_| "vad session lock was poisoned".to_string())?;
        let outputs = match &self.graph {
            VadGraph::V5 {
                input,
                state: state_name,
                sr,
            } => {
                let mut samples = Vec::with_capacity(V5_INPUT_SAMPLES);
                samples.extend_from_slice(&state.context);
                samples.extend_from_slice(window);
                let input_t = Tensor::from_array(([1usize, V5_INPUT_SAMPLES], samples))
                    .map_err(|error| format!("vad input tensor: {error}"))?;
                let state_t = Tensor::from_array((V5_STATE_DIMS, state.h.clone()))
                    .map_err(|error| format!("vad state tensor: {error}"))?;
                session
                    .run(ort::inputs![
                        input.as_str() => input_t,
                        state_name.as_str() => state_t,
                        sr.as_str() => sr_t,
                    ])
                    .map_err(|error| format!("vad onnx run: {error}"))?
            }
            VadGraph::V4 { input, h, c, sr } => {
                let input_t = Tensor::from_array(([1usize, V4_WINDOW_SAMPLES], window.to_vec()))
                    .map_err(|error| format!("vad input tensor: {error}"))?;
                let h_t = Tensor::from_array((V4_STATE_DIMS, state.h.clone()))
                    .map_err(|error| format!("vad h tensor: {error}"))?;
                let c_t = Tensor::from_array((V4_STATE_DIMS, state.c.clone()))
                    .map_err(|error| format!("vad c tensor: {error}"))?;
                session
                    .run(ort::inputs![
                        input.as_str() => input_t,
                        h.as_str() => h_t,
                        c.as_str() => c_t,
                        sr.as_str() => sr_t,
                    ])
                    .map_err(|error| format!("vad onnx run: {error}"))?
            }
        };
        if outputs.len() == 0 {
            return Err("vad session returned no outputs".into());
        }
        let prob_value = outputs.get("output").unwrap_or(&outputs[0]);
        let (_shape, data) = prob_value
            .try_extract_tensor::<f32>()
            .map_err(|error| format!("read vad probability: {error}"))?;
        let prob = data.first().copied().unwrap_or(0.0);
        match &self.graph {
            VadGraph::V5 { .. } => {
                copy_named_state(&outputs, &["state"], &mut state.h);
                if window.len() >= CONTEXT_SAMPLES {
                    let ctx_start = window.len() - CONTEXT_SAMPLES;
                    state.context.copy_from_slice(&window[ctx_start..]);
                }
            }
            VadGraph::V4 { .. } => {
                copy_named_state(&outputs, &["hn", "h"], &mut state.h);
                copy_named_state(&outputs, &["cn", "c"], &mut state.c);
            }
        }
        Ok(prob)
    }
}

fn sr_tensor() -> Result<Tensor<i64>, String> {
    match Tensor::from_array(((), vec![SAMPLE_RATE])) {
        Ok(tensor) => Ok(tensor),
        Err(_) => Tensor::from_array(([1usize], vec![SAMPLE_RATE]))
            .map_err(|error| format!("vad sr tensor: {error}")),
    }
}

fn copy_named_state(outputs: &ort::session::SessionOutputs<'_>, names: &[&str], dest: &mut [f32]) {
    for name in names {
        let Some(value) = outputs.get(*name) else {
            continue;
        };
        let Ok((_shape, data)) = value.try_extract_tensor::<f32>() else {
            continue;
        };
        if data.len() == dest.len() {
            dest.copy_from_slice(data);
            return;
        }
    }
}

fn find_exact(names: &[String], candidates: &[&str]) -> Option<String> {
    for candidate in candidates {
        if let Some(found) = names
            .iter()
            .find(|name| name.eq_ignore_ascii_case(candidate))
        {
            return Some(found.clone());
        }
    }
    None
}

fn load_cpu_session(path: &Path) -> Result<Session, String> {
    Session::builder()
        .map_err(|error| format!("vad session builder: {error}"))?
        .with_intra_threads(1)
        .map_err(|error| format!("vad intra threads: {error}"))?
        .commit_from_file(path)
        .map_err(|error| format!("load vad graph: {error}"))
}

fn pick_name(names: &[String], hints: &[&str]) -> Option<String> {
    for hint in hints {
        if let Some(found) = names.iter().find(|name| {
            name.eq_ignore_ascii_case(hint) || name.to_ascii_lowercase().contains(hint)
        }) {
            return Some(found.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{SpeechCutter, VadEvent, MIN_SILENCE_SAMPLES, WINDOW_SAMPLES};
    use std::path::PathBuf;

    fn installed_vad() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        let dir = PathBuf::from(home)
            .join(".xgrass-chat/apps/local-models/data/models/sensevoice-small-069b2afd73/files");
        ["silero_vad.onnx", "src/silero_vad/data/silero_vad.onnx"]
            .into_iter()
            .map(|name| dir.join(name))
            .find(|path| path.is_file())
    }

    #[test]
    fn cutter_emits_start_then_end_after_silence() {
        let mut cutter = SpeechCutter::new();
        let start = cutter.push_prob(0.9, WINDOW_SAMPLES);
        assert!(matches!(start, Some(VadEvent::Start(_))), "{start:?}");
        assert!(cutter.speaking());
        let silence_windows = (MIN_SILENCE_SAMPLES / WINDOW_SAMPLES) + 2;
        let mut ended = None;
        for _ in 0..silence_windows {
            if let Some(event) = cutter.push_prob(0.01, WINDOW_SAMPLES) {
                ended = Some(event);
                break;
            }
        }
        assert!(matches!(ended, Some(VadEvent::End(_))), "{ended:?}");
        assert!(!cutter.speaking());
    }

    #[test]
    fn noise_below_threshold_is_ignored() {
        let mut cutter = SpeechCutter::new();
        assert_eq!(cutter.push_prob(0.1, WINDOW_SAMPLES), None);
        assert!(!cutter.speaking());
    }

    #[test]
    fn installed_silero_vad_infers_a_window() {
        let Some(path) = installed_vad() else {
            return;
        };
        let vad = super::SileroVad::load(&path).expect("load vad");
        assert!(
            vad.window_samples() == 512 || vad.window_samples() == 1536,
            "{}",
            vad.window_samples()
        );
        let mut state = vad.new_state();
        let window = vec![0.0f32; vad.window_samples()];
        let prob = vad.infer(&mut state, &window).expect("infer");
        assert!(prob.is_finite(), "{prob}");
        let more = vad.infer(&mut state, &window).expect("second infer");
        assert!(more.is_finite(), "{more}");
        let mut session = super::StreamSession::new();
        let silence = vec![0.0f32; vad.window_samples() * 2];
        let pushed = session
            .push(&vad, &silence, 16_000, true)
            .expect("stream silence");
        assert!(pushed.segments.is_empty(), "{:?}", pushed.segments);
        assert!(pushed.partial.is_none());
    }
}
