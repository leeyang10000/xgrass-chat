//! ChibiTTS.synthesize for one utterance, on the weights of a layout-2 GGUF from reference/tts/convert.py.
use chibi_core::gguf::{Gguf, shape_text};
use chibi_core::integer::Matrix;
use chibi_core::linear::accumulate;
use chibi_core::ops::{gelu, layer_norm};
use chibi_core::weights::Weights;

use crate::config::Config;
use crate::film::{BaseVoice, FilmAdapter, FilmAffine, LowRank};
use crate::layout;
use crate::ops::{convolve, depthwise, kernels, softmax, transposed};
use crate::fft::Fft;
use crate::signal::{edge_gain, filter, gaussian, phase_field, phase_field_with_curve, pulse_train, pulse_train_with_phase};

/// Taps of the duration predictor's convolutions.
const TAPS: usize = 3;

struct Linear<'a> {
    w: Matrix<'a>,
    b: &'a [f32],
    inputs: usize,
    outputs: usize,
}

impl Linear<'_> {
    fn apply(&self, x: &[f32], rows: usize) -> Vec<f32> {
        self.w.apply(x, Some(self.b), rows, self.inputs, self.outputs)
    }
}

struct Norm<'a> {
    w: &'a [f32],
    b: &'a [f32],
}

struct Block<'a> {
    norm1: Norm<'a>,
    qkv: Linear<'a>,
    out: Linear<'a>,
    norm2: Norm<'a>,
    /// [taps, channels], turned from the file's [channels, taps] when the model is read.
    depthwise: (Vec<f32>, &'a [f32]),
    expand: Linear<'a>,
    project: Linear<'a>,
}

struct Stack<'a> {
    blocks: Vec<Block<'a>>,
    norm: Norm<'a>,
}

/// A convolution along rows, [outputs, (tap, input)] in the file.
struct Conv<'a> {
    w: Weights<'a>,
    b: &'a [f32],
    inputs: usize,
    outputs: usize,
}

pub struct Model<'a> {
    pub config: Config,
    tokens: Weights<'a>,
    stress: Weights<'a>,
    voices: Weights<'a>,
    frame_voices: Weights<'a>,
    encoder: Stack<'a>,
    duration: (Conv<'a>, Norm<'a>, Conv<'a>, Norm<'a>, Linear<'a>),
    frame_position: Linear<'a>,
    prosody_stack: Stack<'a>,
    prosody_head: Linear<'a>,
    prosody_projection: Linear<'a>,
    acoustic_stack: Stack<'a>,
    harmonic: Linear<'a>,
    noise: Linear<'a>,
    synth_fft: Fft,
    noise_fft: Fft,
}

pub struct Options {
    pub voice: usize,
    pub speed: f32,
    pub pitch_shift: f32,
    pub pitch_range: f32,
    pub seed: u32,
}

pub struct Output {
    pub audio: Vec<f32>,
    /// The frames of each token.
    pub durations: Vec<usize>,
    /// Hz, one value a frame.
    pub f0: Vec<f32>,
}

/// The stages between the ids and the audio that `stages` records, for comparing with PyTorch's.
#[derive(Default)]
pub struct Stages {
    /// The encoder's output, [tokens, channels].
    pub hidden: Vec<f32>,
    /// The duration predictor's output, log(1 + frames) and the logit of a pause's presence, [tokens, 2].
    pub predicted: Vec<f32>,
    /// Each frame's log(F0 / reference), voicing logit and energy after the vowels' voicing and the pitch range, [frames, 3].
    pub prosody: Vec<f32>,
    /// The acoustic stack's output, which the source-filter head reads, [frames, channels].
    pub acoustic: Vec<f32>,
}

struct Tensors<'g, 'a> {
    g: &'g Gguf<'a>,
}

impl<'a> Tensors<'_, 'a> {
    fn stored(&self, name: &str, shape: &[usize]) -> Result<Weights<'a>, String> {
        let t = self.g.tensors.get(name).ok_or_else(|| format!("the model has no {name}"))?;
        if t.shape != shape {
            return Err(format!("{name} is {}, expected {}", shape_text(&t.shape), shape_text(shape)));
        }
        Ok(t.weights)
    }

    /// A tensor that every format keeps as float32 (biases, norms and kernels).
    fn get(&self, name: &str, shape: &[usize]) -> Result<&'a [f32], String> {
        self.stored(name, shape)?.as_f32().ok_or_else(|| format!("{name} is not stored as float32"))
    }

    /// A matrix stored as [outputs, inputs], and its bias.
    fn linear(&self, name: &str, inputs: usize, outputs: usize) -> Result<Linear<'a>, String> {
        Ok(Linear { w: Matrix::new(self.stored(&format!("{name}.weight"), &[outputs, inputs])?, outputs, inputs), b: self.get(&format!("{name}.bias"), &[outputs])?, inputs, outputs })
    }

    fn norm(&self, name: &str, width: usize) -> Result<Norm<'a>, String> {
        Ok(Norm { w: self.get(&format!("{name}.weight"), &[width])?, b: self.get(&format!("{name}.bias"), &[width])? })
    }

    fn conv(&self, name: &str, inputs: usize, outputs: usize) -> Result<Conv<'a>, String> {
        Ok(Conv { w: self.stored(&format!("{name}.weight"), &[outputs, TAPS * inputs])?, b: self.get(&format!("{name}.bias"), &[outputs])?, inputs, outputs })
    }

    fn stack(&self, name: &str, layers: usize, c: &Config) -> Result<Stack<'a>, String> {
        let blocks = (0..layers).map(|k| {
            let at = format!("{name}.blocks.{k}");
            Ok(Block {
                norm1: self.norm(&format!("{at}.norm1"), c.channels)?,
                qkv: self.linear(&format!("{at}.attention.qkv"), c.channels, 3 * c.channels)?,
                out: self.linear(&format!("{at}.attention.out"), c.channels, c.channels)?,
                norm2: self.norm(&format!("{at}.norm2"), c.channels)?,
                depthwise: (transposed(self.get(&format!("{at}.depthwise.weight"), &[c.channels, c.kernel])?, c.channels, c.kernel),
                            self.get(&format!("{at}.depthwise.bias"), &[c.channels])?),
                expand: self.linear(&format!("{at}.expand"), c.channels, c.feedforward)?,
                project: self.linear(&format!("{at}.project"), c.feedforward, c.channels)?,
            })
        }).collect::<Result<Vec<_>, String>>()?;
        Ok(Stack { blocks, norm: self.norm(&format!("{name}.norm"), c.channels)? })
    }
}

/// A new time line for spoken frames, from the `retime` of `synthesize_retimed`.
pub struct Retimed {
    /// For each frame to sound, the spoken frame it is taken from; between two frames they are mixed.
    pub source: Vec<f32>,
    /// The pitch of each frame to sound in Hz. At 0 only the noise is heard.
    pub f0: Vec<f32>,
    /// How many of the new frames each token has.
    pub durations: Vec<usize>,
}

/// Strictly opt-in singing vocoder controls for `synthesize_retimed_with_options`.
/// Default (`0.0`) is bit-exact identical to `synthesize_retimed`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RetimeOptions {
    /// Glottal-phase-synchronized breath noise modulation depth in `[0.0, 1.0]`.
    /// At `0.0` (default), white noise is untouched.
    pub glottal_noise_mod: f32,
    /// Phase offset in radians for `cos(2*pi*ph + offset)` (default `0.0`).
    pub glottal_phase_offset: f32,
}

impl<'a> Model<'a> {
    pub fn new(g: &Gguf<'a>) -> Result<Self, String> {
        g.require_layout(layout::ARCH, layout::LAYOUT)?;
        let c = Config::read(g)?;
        g.require_tensors(&layout::tensors(c.encoder_layers, c.prosody_layers, c.acoustic_layers))?;
        layout::require_fixed(g)?;
        let w = Tensors { g };
        let (channels, predictor, voices) = (c.channels, c.predictor, c.voices.len());
        Ok(Model {
            tokens: w.stored("tokens.weight", &[c.symbols.len(), channels])?,
            stress: w.stored("stress.weight", &[c.pitch_values, channels])?,
            voices: w.stored("voices.weight", &[voices, channels])?,
            frame_voices: w.stored("frame_voices.weight", &[voices, channels])?,
            encoder: w.stack("encoder", c.encoder_layers, &c)?,
            duration: (w.conv("duration.conv1", channels, predictor)?, w.norm("duration.norm1", predictor)?,
                       w.conv("duration.conv2", predictor, predictor)?, w.norm("duration.norm2", predictor)?,
                       w.linear("duration.out", predictor, 2)?),
            frame_position: w.linear("frame_position", 3, channels)?,
            prosody_stack: w.stack("prosody_stack", c.prosody_layers, &c)?,
            prosody_head: w.linear("prosody_head", channels, 3)?,
            prosody_projection: w.linear("prosody_projection", 3, channels)?,
            acoustic_stack: w.stack("acoustic_stack", c.acoustic_layers, &c)?,
            harmonic: w.linear("vocoder.harmonic", channels, c.cep_causal + c.cep_anti + c.hop / c.synth_hop)?,
            noise: w.linear("vocoder.noise", channels, c.noise_cep + c.hop / c.noise_hop)?,
            synth_fft: Fft::new(c.synth_fft),
            noise_fft: Fft::new(c.noise_fft),
            config: c,
        })
    }

    pub fn voices(&self) -> usize {
        self.config.voices.len()
    }

    fn attention(&self, x: &[f32], rows: usize, block: &Block, table: &(Vec<f32>, Vec<f32>)) -> Vec<f32> {
        let (channels, heads) = (self.config.channels, self.config.heads);
        let width = channels / heads;
        let qkv = block.qkv.apply(x, rows);
        let scale = 1.0 / (width as f32).sqrt();
        let mut mixed = vec![0f32; rows * channels];
        let (mut q, mut kt, mut v) = (vec![0f32; rows * width], vec![0f32; width * rows], vec![0f32; rows * width]);
        let mut scores = vec![0f32; rows * rows];
        for h in 0..heads {
            for t in 0..rows {
                let base = t * 3 * channels + h * width;
                for i in 0..width / 2 {
                    let (cos, sin) = (table.0[t * width / 2 + i], table.1[t * width / 2 + i]);
                    let (qa, qb) = (qkv[base + 2 * i], qkv[base + 2 * i + 1]);
                    let (ka, kb) = (qkv[base + channels + 2 * i], qkv[base + channels + 2 * i + 1]);
                    q[t * width + 2 * i] = qa * cos - qb * sin;
                    q[t * width + 2 * i + 1] = qa * sin + qb * cos;
                    kt[2 * i * rows + t] = ka * cos - kb * sin;
                    kt[(2 * i + 1) * rows + t] = ka * sin + kb * cos;
                }
                v[t * width..(t + 1) * width].copy_from_slice(&qkv[base + 2 * channels..base + 2 * channels + width]);
            }
            scores.fill(0.0);
            accumulate(&q, &kt, rows, width, rows, &mut scores);
            for row in scores.chunks_exact_mut(rows) {
                softmax(row, scale);
            }
            let mut out = vec![0f32; rows * width];
            accumulate(&scores, &v, rows, rows, width, &mut out);
            for t in 0..rows {
                mixed[t * channels + h * width..t * channels + (h + 1) * width].copy_from_slice(&out[t * width..(t + 1) * width]);
            }
        }
        block.out.apply(&mixed, rows)
    }

    fn stack(
        &self,
        stack: &Stack,
        mut x: Vec<f32>,
        rows: usize,
        films: Option<&[FilmAffine]>,
        low_ranks: Option<&[LowRank<'_>]>,
        out_film: Option<&FilmAffine>,
    ) -> Vec<f32> {
        let channels = self.config.channels;
        let width = channels / self.config.heads;
        // model.rotary_table, in float32 as PyTorch computes it.
        let mut table = (Vec::with_capacity(rows * width / 2), Vec::with_capacity(rows * width / 2));
        let inverse: Vec<f32> = (0..width / 2).map(|i| 1.0 / 10000f32.powf((2 * i) as f32 / width as f32)).collect();
        for t in 0..rows {
            for inv in &inverse {
                let angle = t as f32 * inv;
                table.0.push(angle.cos());
                table.1.push(angle.sin());
            }
        }
        for (idx, block) in stack.blocks.iter().enumerate() {
            if let Some(films) = films {
                films[idx].apply_in_place(&mut x);
            }
            if let Some(low_ranks) = low_ranks {
                low_ranks[idx].apply_residual(&mut x, rows);
            }
            let mut y = x.clone();
            layer_norm(&mut y, block.norm1.w, block.norm1.b);
            for (a, b) in x.iter_mut().zip(self.attention(&y, rows, block, &table)) {
                *a += b;
            }
            let mut y = x.clone();
            layer_norm(&mut y, block.norm2.w, block.norm2.b);
            let near = depthwise(&y, &block.depthwise.0, block.depthwise.1, rows, channels, self.config.kernel);
            let mut wide = block.expand.apply(&near, rows);
            gelu(&mut wide);
            for (a, b) in x.iter_mut().zip(block.project.apply(&wide, rows)) {
                *a += b;
            }
        }
        layer_norm(&mut x, stack.norm.w, stack.norm.b);
        if let Some(out_film) = out_film {
            out_film.apply_in_place(&mut x);
        }
        x
    }

    fn voice_embedding(
        &self,
        table: &Weights<'a>,
        o_voice: usize,
        film: Option<&FilmAdapter<'_>>,
        delta: Option<&[f32]>,
    ) -> Vec<f32> {
        let channels = self.config.channels;
        let mut voice = vec![0f32; channels];
        match film.map(|f| f.meta.base_voice) {
            None => table.values(o_voice * channels, channels, &mut voice),
            Some(BaseVoice::Index(idx)) => table.values(idx * channels, channels, &mut voice),
            Some(BaseVoice::Mean) => {
                let n_voices = self.voices();
                let mut row = vec![0f32; channels];
                for v in 0..n_voices {
                    table.values(v * channels, channels, &mut row);
                    for (acc, &r) in voice.iter_mut().zip(&row) {
                        *acc += r;
                    }
                }
                let denom = n_voices as f32;
                for acc in &mut voice {
                    *acc /= denom;
                }
            }
        }
        if let Some(d) = delta {
            for (v, &dv) in voice.iter_mut().zip(d) {
                *v += dv;
            }
        }
        voice
    }

    /// Speech for one utterance of token ids and pitch marks, edge tokens included. `timing` takes the frames predicted for
    /// each token, at the speed of `o`, and gives those to speak with. `noise` and `phase_white` replace the generated
    /// noise, for comparing with PyTorch.
    pub fn synthesize<E: From<String>>(&self, ids: &[usize], stress: &[usize], o: &Options, noise: Option<&[f32]>, phase_white: Option<&[f32]>,
                                       timing: impl FnOnce(Vec<usize>) -> Result<Vec<usize>, E>) -> Result<Output, E> {
        self.run(
            ids,
            stress,
            o,
            None,
            noise,
            phase_white,
            timing,
            None::<fn(&[f32], &[usize]) -> Result<Vec<f32>, E>>,
            None,
            None::<fn(&[usize], &[f32]) -> Result<Vec<f32>, E>>,
            None::<fn(&[usize], &[f32]) -> Result<Retimed, E>>,
            RetimeOptions::default(),
        )
    }

    /// `synthesize` modulated by an optional hot-swapped `FiLMVoiceAdapterV1`. When `film` is `None`,
    /// output is bit-exact identical to `synthesize`.
    #[allow(clippy::too_many_arguments)]
    pub fn synthesize_with_film<E: From<String>>(
        &self,
        ids: &[usize],
        stress: &[usize],
        o: &Options,
        film: Option<&FilmAdapter<'_>>,
        noise: Option<&[f32]>,
        phase_white: Option<&[f32]>,
        timing: impl FnOnce(Vec<usize>) -> Result<Vec<usize>, E>,
    ) -> Result<Output, E> {
        self.run(
            ids,
            stress,
            o,
            film,
            noise,
            phase_white,
            timing,
            None::<fn(&[f32], &[usize]) -> Result<Vec<f32>, E>>,
            None,
            None::<fn(&[usize], &[f32]) -> Result<Vec<f32>, E>>,
            None::<fn(&[usize], &[f32]) -> Result<Retimed, E>>,
            RetimeOptions::default(),
        )
    }

    /// `synthesize_with_film` with an additional vocoder-only F0 override callback.
    ///
    /// The acoustic stack always runs on the model's own predicted prosody so formants stay inside
    /// the training distribution; `vocoder_f0` replaces only the excitation pitch passed to the
    /// harmonic vocoder and returned in `Output.f0`. Frames with `vocoder_f0[t] <= 0.0` mute the
    /// harmonic pulse excitation while preserving the noise branch for unvoiced consonants and rests.
    #[allow(clippy::too_many_arguments)]
    pub fn synthesize_with_film_and_controls<E: From<String>>(
        &self,
        ids: &[usize],
        stress: &[usize],
        o: &Options,
        film: Option<&FilmAdapter<'_>>,
        noise: Option<&[f32]>,
        phase_white: Option<&[f32]>,
        timing: impl FnOnce(Vec<usize>) -> Result<Vec<usize>, E>,
        vocoder_f0: impl FnOnce(&[f32], &[usize]) -> Result<Vec<f32>, E>,
    ) -> Result<Output, E> {
        self.run(
            ids,
            stress,
            o,
            film,
            noise,
            phase_white,
            timing,
            Some(vocoder_f0),
            None,
            None::<fn(&[usize], &[f32]) -> Result<Vec<f32>, E>>,
            None::<fn(&[usize], &[f32]) -> Result<Retimed, E>>,
            RetimeOptions::default(),
        )
    }

    /// Speaks at the durations of `timing`, then lays the spoken frames out on another time line, such as a song's.
    ///
    /// The network only ever sees what `timing` gives, so a vowel can be held for as long as wanted while every spoken
    /// duration stays one the model was trained on. `retime` gets the spoken durations and each spoken frame's energy.
    #[allow(clippy::too_many_arguments)]
    pub fn synthesize_retimed<E: From<String>>(
        &self,
        ids: &[usize],
        stress: &[usize],
        o: &Options,
        film: Option<&FilmAdapter<'_>>,
        timing: impl FnOnce(Vec<usize>) -> Result<Vec<usize>, E>,
        retime: impl FnOnce(&[usize], &[f32]) -> Result<Retimed, E>,
    ) -> Result<Output, E> {
        self.run(
            ids,
            stress,
            o,
            film,
            None,
            None,
            timing,
            None::<fn(&[f32], &[usize]) -> Result<Vec<f32>, E>>,
            None,
            None::<fn(&[usize], &[f32]) -> Result<Vec<f32>, E>>,
            Some(retime),
            RetimeOptions::default(),
        )
    }

    /// Like `synthesize_retimed`, with optional per-source-frame `acoustic_lf0` override (in
    /// `ln(f0_hz / config.pitch_reference)` units, fed into `prosody_projection` + `acoustic_stack`)
    /// and optional `RetimeOptions` (glottal-phase-synchronized breath noise modulation).
    #[allow(clippy::too_many_arguments)]
    pub fn synthesize_retimed_with_options<E: From<String>>(
        &self,
        ids: &[usize],
        stress: &[usize],
        o: &Options,
        film: Option<&FilmAdapter<'_>>,
        timing: impl FnOnce(Vec<usize>) -> Result<Vec<usize>, E>,
        acoustic_lf0: Option<impl FnOnce(&[usize], &[f32]) -> Result<Vec<f32>, E>>,
        retime: impl FnOnce(&[usize], &[f32]) -> Result<Retimed, E>,
        retime_opts: RetimeOptions,
    ) -> Result<Output, E> {
        self.run(
            ids,
            stress,
            o,
            film,
            None,
            None,
            timing,
            None::<fn(&[f32], &[usize]) -> Result<Vec<f32>, E>>,
            None,
            acoustic_lf0,
            Some(retime),
            retime_opts,
        )
    }

    /// `synthesize` with its stages. Given `durations`, the frames take them in place of the predicted ones, so that the
    /// later stages can be compared with PyTorch's where a duration rounds otherwise; `predicted` stays the model's.
    pub fn stages(&self, ids: &[usize], stress: &[usize], o: &Options, noise: Option<&[f32]>, phase_white: Option<&[f32]>,
                  durations: Option<&[usize]>) -> Result<(Output, Stages), String> {
        self.stages_with_film(ids, stress, o, None, noise, phase_white, durations)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stages_with_film(
        &self,
        ids: &[usize],
        stress: &[usize],
        o: &Options,
        film: Option<&FilmAdapter<'_>>,
        noise: Option<&[f32]>,
        phase_white: Option<&[f32]>,
        durations: Option<&[usize]>,
    ) -> Result<(Output, Stages), String> {
        let mut stages = Stages::default();
        let timing = |predicted| Ok::<_, String>(durations.map_or(predicted, <[usize]>::to_vec));
        let out = self.run(
            ids,
            stress,
            o,
            film,
            noise,
            phase_white,
            timing,
            None::<fn(&[f32], &[usize]) -> Result<Vec<f32>, String>>,
            Some(&mut stages),
            None::<fn(&[usize], &[f32]) -> Result<Vec<f32>, String>>,
            None::<fn(&[usize], &[f32]) -> Result<Retimed, String>>,
            RetimeOptions::default(),
        )?;
        Ok((out, stages))
    }

    // Inlined into each caller, so that the wasm, which never records, keeps no recording: 784 bytes of its 177 KB
    // (2026-11-24).
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn run<E: From<String>>(
        &self,
        ids: &[usize],
        stress: &[usize],
        o: &Options,
        film: Option<&FilmAdapter<'_>>,
        noise: Option<&[f32]>,
        phase_white: Option<&[f32]>,
        timing: impl FnOnce(Vec<usize>) -> Result<Vec<usize>, E>,
        vocoder_f0: Option<impl FnOnce(&[f32], &[usize]) -> Result<Vec<f32>, E>>,
        record: Option<&mut Stages>,
        acoustic_lf0: Option<impl FnOnce(&[usize], &[f32]) -> Result<Vec<f32>, E>>,
        retime: Option<impl FnOnce(&[usize], &[f32]) -> Result<Retimed, E>>,
        retime_opts: RetimeOptions,
    ) -> Result<Output, E> {
        let c = &self.config;
        let (n, channels) = (ids.len(), c.channels);
        let voice_ok = film.is_some() || o.voice < self.voices();
        if n == 0 || n > c.max_tokens || stress.len() != n || !voice_ok {
            return Err(String::from("expected 1 to max_tokens ids, as many pitch marks, and a known voice").into());
        }
        if ids.iter().any(|&i| i >= c.symbols.len()) || stress.iter().any(|&s| s >= c.pitch_values) {
            return Err(String::from("an id or a pitch mark is out of range").into());
        }
        if !(0.25..=4.0).contains(&o.speed) || !o.pitch_shift.is_finite() || !(0.0..=3.0).contains(&o.pitch_range) {
            return Err(String::from("speed must be between 0.25 and 4, pitch_shift finite and pitch_range between 0 and 3").into());
        }
        let mut x = vec![0f32; n * channels];
        let (mut token, mut pitch) = (vec![0f32; channels], vec![0f32; channels]);
        let voice = self.voice_embedding(
            &self.voices,
            o.voice,
            film,
            film.map(|f| f.token_voice_delta.as_slice()),
        );
        for t in 0..n {
            self.tokens.values(ids[t] * channels, channels, &mut token);
            self.stress.values(stress[t] * channels, channels, &mut pitch);
            for i in 0..channels {
                x[t * channels + i] = token[i] + pitch[i] + voice[i];
            }
        }
        let hidden = self.stack(
            &self.encoder,
            x,
            n,
            film.map(|f| f.encoder_films.as_slice()),
            film.and_then(|f| f.encoder_lr.as_deref()),
            None,
        );
        let predicted = self.predict_durations(&hidden, n, film);
        let durations = timing(self.durations(&predicted, ids, o.speed))?;
        if durations.len() != n {
            return Err(String::from("expected a duration for each token").into());
        }
        // Saturating, since the sum of given durations could wrap to a small one in wasm's 32 bits.
        let frames = durations.iter().fold(0usize, |sum, &d| sum.saturating_add(d));
        if frames == 0 || frames > c.max_frames {
            return Err(String::from("the utterance has no frames or more than max_frames: split the text").into());
        }
        let mut owner = Vec::with_capacity(frames);
        let mut place = Vec::with_capacity(frames * 3);
        let is_singing = vocoder_f0.is_some();
        for (t, &count) in durations.iter().enumerate() {
            let sustain_vowel = is_singing && c.vowels[ids[t]] && count > 20;
            let ln_dur = if sustain_vowel {
                (20.0f32).ln_1p() / 4.0
            } else {
                (count as f32).ln_1p() / 4.0
            };
            for k in 0..count {
                owner.push(t);
                let relative = if sustain_vowel {
                    sustain_vowel_relative(k, count)
                } else {
                    (k as f32 + 0.5) / count as f32
                };
                place.extend_from_slice(&[relative, 1.0 - relative, ln_dur]);
            }
        }
        let mut x = self.frame_position.apply(&place, frames);
        let frame_voice = self.voice_embedding(
            &self.frame_voices,
            o.voice,
            film,
            film.map(|f| f.frame_voice_delta.as_slice()),
        );
        for t in 0..frames {
            for i in 0..channels {
                x[t * channels + i] += hidden[owner[t] * channels + i] + frame_voice[i];
            }
        }
        // Each frame's log(F0 / reference), voicing and energy.
        let melody = self.stack(
            &self.prosody_stack,
            x,
            frames,
            film.map(|f| f.prosody_films.as_slice()),
            film.and_then(|f| f.prosody_lr.as_deref()),
            film.map(|f| &f.prosody_out_film),
        );
        let mut prosody = self.prosody_head.apply(&melody, frames);
        if let Some(f) = film {
            for row in prosody.chunks_exact_mut(3) {
                row[0] += f.prosody_head_bias[0];
                row[1] += f.prosody_head_bias[1];
                row[2] += f.prosody_head_bias[2];
            }
        }
        for t in 0..frames {
            if c.vowels[ids[owner[t]]] {
                prosody[3 * t + 1] = prosody[3 * t + 1].max(2.0);
            }
        }
        if o.pitch_range != 1.0 {
            let voiced: Vec<usize> = (0..frames).filter(|&t| prosody[3 * t + 1] > 0.0).collect();
            let mean = voiced.iter().map(|&t| prosody[3 * t]).sum::<f32>() / voiced.len().max(1) as f32;
            for t in 0..frames {
                prosody[3 * t] = mean + (prosody[3 * t] - mean) * o.pitch_range;
            }
        }
        let told_lf0 = match acoustic_lf0 {
            Some(override_fn) => {
                let spoken_lf0: Vec<f32> = (0..frames).map(|t| prosody[3 * t]).collect();
                let overridden = override_fn(&durations, &spoken_lf0)?;
                if overridden.len() != frames {
                    return Err(String::from("acoustic_lf0 must return one log-F0 per spoken frame").into());
                }
                if overridden.iter().any(|v| !v.is_finite()) {
                    return Err(String::from("acoustic_lf0 must contain finite values").into());
                }
                Some(overridden)
            }
            None => None,
        };
        let told: Vec<f32> = (0..frames).flat_map(|t| {
            let lf0 = told_lf0.as_ref().map_or(prosody[3 * t], |v| v[t]);
            [lf0.clamp(-2.0, 1.8), if prosody[3 * t + 1] > 0.0 { 1.0 } else { 0.0 }, prosody[3 * t + 2].clamp(-4.5, 3.0)]
        }).collect();
        let net_f0: Vec<f32> = (0..frames).map(|t| (c.pitch_reference * (prosody[3 * t] + o.pitch_shift).exp()).clamp(c.f0_min, c.f0_max)).collect();
        let mut x = self.prosody_projection.apply(&told, frames);
        for (a, b) in x.iter_mut().zip(&melody) {
            *a += b;
        }
        if let Some(f) = film {
            f.prosody_proj_film.apply_in_place(&mut x);
        }
        let acoustic = self.stack(
            &self.acoustic_stack,
            x,
            frames,
            film.map(|f| f.acoustic_films.as_slice()),
            film.and_then(|f| f.acoustic_lr.as_deref()),
            film.map(|f| &f.acoustic_out_film),
        );
        if let Some(retime) = retime {
            let energy: Vec<f32> = prosody.chunks_exact(3).map(|row| row[2]).collect();
            let Retimed { source, f0, durations } = retime(&durations, &energy)?;
            if source.is_empty() || f0.len() != source.len() || durations.len() != n || durations.iter().sum::<usize>() != source.len() {
                return Err(String::from("retime must return a pitch for each frame, and durations of all tokens that add up to the frames").into());
            }
            if source.iter().chain(&f0).any(|v| !v.is_finite()) {
                return Err(String::from("retime must return finite numbers").into());
            }
            let (mut moved, mut spoken_f0) = (vec![0f32; source.len() * channels], vec![0f32; source.len()]);
            for (t, &at) in source.iter().enumerate() {
                let here = (at.max(0.0) as usize).min(frames - 1);
                let (next, w) = ((here + 1).min(frames - 1), (at - here as f32).clamp(0.0, 1.0));
                spoken_f0[t] = net_f0[here] * (1.0 - w) + net_f0[next] * w;
                for i in 0..channels {
                    moved[t * channels + i] = acoustic[here * channels + i] * (1.0 - w) + acoustic[next * channels + i] * w;
                }
            }
            let mut audio = self.vocode(&moved, &f0, &spoken_f0, o, film, noise, phase_white, retime_opts)?;
            let edge = |token: usize| if c.edges[ids[token]] { durations[token] } else { 0 };
            edge_gain(&mut audio, edge(0), edge(n - 1), c.hop);
            return Ok(Output { audio, durations, f0 });
        }
        let f0 = match vocoder_f0 {
            Some(override_fn) => {
                let overridden = override_fn(&net_f0, &durations)?;
                if overridden.len() != frames {
                    return Err(String::from("vocoder_f0 must return one frequency per frame").into());
                }
                if overridden.iter().any(|v| !v.is_finite()) {
                    return Err(String::from("vocoder_f0 must contain finite frequencies").into());
                }
                overridden
            }
            None => net_f0.clone(),
        };
        let mut audio = self.vocode(&acoustic, &f0, &net_f0, o, film, noise, phase_white, RetimeOptions::default())?;
        let lead = if c.edges[ids[0]] { durations[0] } else { 0 };
        let trail = if c.edges[ids[n - 1]] { durations[n - 1] } else { 0 };
        edge_gain(&mut audio, lead, trail, c.hop);
        if let Some(stages) = record {
            *stages = Stages { hidden, predicted, prosody, acoustic };
        }
        Ok(Output { audio, durations, f0 })
    }

    /// The duration predictor's output for each token: log(1 + frames) and the logit of a pause's presence.
    fn predict_durations(&self, hidden: &[f32], n: usize, film: Option<&FilmAdapter<'_>>) -> Vec<f32> {
        let (conv1, norm1, conv2, norm2, out) = &self.duration;
        let mut d = convolve(hidden, &kernels(&conv1.w, conv1.outputs, TAPS, conv1.inputs), conv1.b, n, conv1.inputs, conv1.outputs, TAPS);
        gelu(&mut d);
        layer_norm(&mut d, norm1.w, norm1.b);
        if let Some(f) = film {
            f.duration_film.apply_in_place(&mut d);
        }
        let mut d = convolve(&d, &kernels(&conv2.w, conv2.outputs, TAPS, conv2.inputs), conv2.b, n, conv2.inputs, conv2.outputs, TAPS);
        gelu(&mut d);
        layer_norm(&mut d, norm2.w, norm2.b);
        let mut pred = out.apply(&d, n);
        if let Some(f) = film {
            for row in pred.chunks_exact_mut(2) {
                row[0] += f.duration_bias[0];
                row[1] += f.duration_bias[1];
            }
        }
        pred
    }

    /// The frames of each token. A token that is neither a phone nor an edge is dropped unless the model keeps it.
    fn durations(&self, d: &[f32], ids: &[usize], speed: f32) -> Vec<usize> {
        let c = &self.config;
        (0..ids.len()).map(|t| {
            let frames = ((d[2 * t].clamp(0.0, 400f32.ln_1p()).exp_m1()) / speed).round_ties_even().max(1.0) as usize;
            if c.phones[ids[t]] || c.edges[ids[t]] || d[2 * t + 1] > 0.0 { frames } else { 0 }
        }).collect()
    }

    /// The source-filter head: a pulse train through each frame's harmonic filter, plus noise through its noise filter.
    #[allow(clippy::too_many_arguments)]
    fn vocode(
        &self,
        acoustic: &[f32],
        f0: &[f32],
        fallback_f0: &[f32],
        o: &Options,
        film: Option<&FilmAdapter<'_>>,
        noise: Option<&[f32]>,
        phase_white: Option<&[f32]>,
        retime_opts: RetimeOptions,
    ) -> Result<Vec<f32>, String> {
        let c = &self.config;
        let frames = f0.len();
        let samples = frames * c.hop;
        let transformed;
        let voc_in: &[f32] = if let Some(f) = film {
            transformed = f.vocoder_in_film.apply_copy(acoustic);
            &transformed
        } else {
            acoustic
        };
        let mut h = self.harmonic.apply(voc_in, frames);
        let (hw, h_steps, split) = (self.harmonic.outputs, c.hop / c.synth_hop, c.cep_causal + c.cep_anti);
        if let Some(f) = film {
            if let Some(ref lr) = f.harmonic_lr {
                lr.apply_add(voc_in, frames, &mut h);
            }
            for row in h.chunks_exact_mut(hw) {
                for (v, &b) in row.iter_mut().zip(&f.harmonic_bias) {
                    *v += b;
                }
            }
        }
        let lifter = |i: usize| if i == 0 { 2.0 } else { 1.0 / (1.0 + i as f32 / 4.0) };
        let harmonic_frames = h_steps * frames + 3;
        let bins = c.synth_fft / 2 + 1;
        let smooth = film.and_then(|f| f.meta.phase_noise_smooth).unwrap_or(c.phase_smooth);
        let start_hz = film.and_then(|f| f.meta.phase_noise_start_hz).unwrap_or(c.phase_start);
        let full_hz = film.and_then(|f| f.meta.phase_noise_full_hz).unwrap_or(c.phase_full);
        let field = if let Some(depth) = film.and_then(|f| f.meta.phase_noise) {
            if depth > 0.0 {
                let rows = harmonic_frames + 2 * smooth;
                let generated;
                let white = match phase_white {
                    Some(white) => white.get(..rows * bins).ok_or("the phase noise given is shorter than the utterance needs")?,
                    None => { generated = gaussian(rows * bins, o.seed.wrapping_add(104_729)); &generated[..] }
                };
                Some(phase_field(white, bins, smooth, depth, start_hz, full_hz, c.sample_rate, c.synth_fft))
            } else {
                None
            }
        } else if let Some(ref curve) = c.phase_noise_curve {
            if curve.iter().any(|&v| v > 0.0) {
                let rows = harmonic_frames + 2 * smooth;
                let generated;
                let white = match phase_white {
                    Some(white) => white.get(..rows * bins).ok_or("the phase noise given is shorter than the utterance needs")?,
                    None => { generated = gaussian(rows * bins, o.seed.wrapping_add(104_729)); &generated[..] }
                };
                Some(phase_field_with_curve(white, bins, smooth, curve))
            } else {
                None
            }
        } else {
            let voice_idx = match film.map(|f| f.meta.base_voice) {
                None => o.voice,
                Some(BaseVoice::Index(idx)) => idx,
                Some(BaseVoice::Mean) => 0,
            };
            match c.phase_noise.get(voice_idx).copied().filter(|depth| *depth > 0.0) {
                Some(depth) => {
                    let rows = harmonic_frames + 2 * smooth;
                    let generated;
                    let white = match phase_white {
                        Some(white) => white.get(..rows * bins).ok_or("the phase noise given is shorter than the utterance needs")?,
                        None => { generated = gaussian(rows * bins, o.seed.wrapping_add(104_729)); &generated[..] }
                    };
                    Some(phase_field(white, bins, smooth, depth, start_hz, full_hz, c.sample_rate, c.synth_fft))
                }
                None => None,
            }
        };
        let rotate = field.as_ref().map(|f| move |frame: usize, k: usize| f[frame * bins + k]);
        let glottal_depth = if retime_opts.glottal_noise_mod.is_finite() {
            retime_opts.glottal_noise_mod.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (pulses, glottal_phase) = build_pulses(f0, fallback_f0, c.sample_rate, c.hop, c.harmonic_limit, glottal_depth > 0.0);
        let voiced = filter(&pulses, &self.synth_fft, c.synth_hop, harmonic_frames, |f, cepstrum| {
            let sub = f.min(h_steps * frames - 1);
            let (here, next) = (sub / h_steps, ((sub + 1) / h_steps).min(frames - 1));
            for i in 0..c.cep_causal {
                cepstrum[i] = 0.5 * (h[here * hw + i] + h[next * hw + i]) * lifter(i);
            }
            for i in 0..c.cep_anti {
                let at = c.cep_causal + i;
                cepstrum[c.synth_fft - 1 - i] = 0.5 * (h[here * hw + at] + h[next * hw + at]) * lifter(i + 1);
            }
            cepstrum[0] += h[here * hw + split + sub % h_steps];
        }, rotate.as_ref().map(|r| r as &dyn Fn(usize, usize) -> f32), c.ola_gain_lin.as_deref());
        let mut g = self.noise.apply(voc_in, frames);
        let (gw, g_steps) = (self.noise.outputs, c.hop / c.noise_hop);
        if let Some(f) = film {
            if let Some(ref lr) = f.noise_lr {
                lr.apply_add(voc_in, frames, &mut g);
            }
            for row in g.chunks_exact_mut(gw) {
                for (v, &b) in row.iter_mut().zip(&f.noise_bias) {
                    *v += b;
                }
            }
        }
        let generated;
        let modulated;
        let noise_raw = match noise {
            Some(noise) => noise.get(..samples).ok_or("the noise given is shorter than the utterance's samples")?,
            None => { generated = gaussian(samples, o.seed); &generated[..] }
        };
        let noise = if glottal_depth > 0.0 {
            let phase_off = if retime_opts.glottal_phase_offset.is_finite() {
                retime_opts.glottal_phase_offset
            } else {
                0.0
            };
            modulated = modulate_glottal_noise(noise_raw, &glottal_phase, f0, c.hop, glottal_depth, phase_off);
            &modulated[..]
        } else {
            noise_raw
        };
        let unvoiced = filter(noise, &self.noise_fft, c.noise_hop, g_steps * frames + 3, |f, cepstrum| {
            let sub = f.min(g_steps * frames - 1);
            let here = sub / g_steps;
            for i in 0..c.noise_cep {
                cepstrum[i] = g[here * gw + i] * lifter(i);
            }
            cepstrum[0] += g[here * gw + c.noise_cep + sub % g_steps];
        }, None, None);
        Ok(voiced.iter().zip(&unvoiced).map(|(a, b)| a + b).collect())
    }
}

/// Maps a frame index `k` inside a sustained sung vowel (`count > 20`) onto an
/// Attack (`0.05..0.32`) -> Sustain plateau (`0.32..0.68`) -> Release (`0.68..0.95`) curve so the
/// body of a held note stays inside the phoneme's speaking-distribution formant sweet spot
/// without touching any vocoder timbre, noise, or harmonic-leveling parameters.
#[inline]
fn sustain_vowel_relative(k: usize, count: usize) -> f32 {
    if k < 4 {
        0.05 + 0.27 * ((k as f32 + 0.5) / 4.0)
    } else if k < count - 4 {
        0.32 + 0.36 * (((k - 4) as f32 + 0.5) / (count - 8) as f32)
    } else {
        0.68 + 0.27 * (((k - (count - 4)) as f32 + 0.5) / 4.0)
    }
}

/// Builds the harmonic pulse excitation. When every frame has `f0[t] > 0.0`, calls `pulse_train`
/// directly for bit-exact parity with standard TTS synthesis. When any frame has `f0[t] <= 0.0`,
/// fills unvoiced frames with the nearest positive pitch so `pulse_train` never chirps toward 1 Hz,
/// then smoothly gates those frames to zero.
fn build_pulses(f0: &[f32], fallback_f0: &[f32], sample_rate: f32, hop: usize, limit: f32, record_phase: bool) -> (Vec<f32>, Vec<f32>) {
    let has_unvoiced = f0.iter().any(|&v| v <= 0.0);
    if !has_unvoiced {
        return if record_phase {
            pulse_train_with_phase(f0, sample_rate, hop, limit)
        } else {
            (pulse_train(f0, sample_rate, hop, limit), Vec::new())
        };
    }
    let frames = f0.len();
    let mut continuous = vec![0.0f32; frames];
    let mut last_pos: Option<f32> = None;
    for t in 0..frames {
        if f0[t] > 0.0 {
            continuous[t] = f0[t];
            last_pos = Some(f0[t]);
        } else if let Some(prev) = last_pos {
            continuous[t] = prev;
        }
    }
    let mut next_pos: Option<f32> = None;
    for t in (0..frames).rev() {
        if f0[t] > 0.0 {
            next_pos = Some(f0[t]);
        } else if continuous[t] <= 0.0 {
            continuous[t] = next_pos.unwrap_or_else(|| fallback_f0[t].max(1.0));
        }
    }
    let (mut pulses, phases) = if record_phase {
        pulse_train_with_phase(&continuous, sample_rate, hop, limit)
    } else {
        (pulse_train(&continuous, sample_rate, hop, limit), Vec::new())
    };
    let ramp = (hop / 4).clamp(1, 32);
    let mut prev_gain = if f0[0] > 0.0 { 1.0f32 } else { 0.0f32 };
    for t in 0..frames {
        let target_gain = if f0[t] > 0.0 { 1.0f32 } else { 0.0f32 };
        let frame = &mut pulses[t * hop..(t + 1) * hop];
        if (target_gain - prev_gain).abs() > 0.0 {
            for (i, s) in frame.iter_mut().enumerate() {
                let g = if i < ramp {
                    prev_gain + (target_gain - prev_gain) * ((i as f32 + 0.5) / ramp as f32)
                } else {
                    target_gain
                };
                *s *= g;
            }
        } else if target_gain == 0.0 {
            frame.fill(0.0);
        }
        prev_gain = target_gain;
    }
    (pulses, phases)
}

/// Modulates white excitation noise in lockstep with the glottal phase on voiced singing frames
/// (`f0[t] > 0.0`), smoothly ramping to unity across voiced/unvoiced boundaries and normalizing
/// by `1 / sqrt(1 + 0.5 * d^2)` so total noise RMS stays constant.
fn modulate_glottal_noise(noise: &[f32], phases: &[f32], f0: &[f32], hop: usize, depth: f32, phase_offset: f32) -> Vec<f32> {
    let mut out = noise.to_vec();
    let frames = f0.len();
    let ramp = (hop / 4).clamp(1, 32);
    let mut prev_gate = if f0[0] > 0.0 { 1.0f32 } else { 0.0f32 };
    let full_rms_inv = 1.0 / (1.0 + 0.5 * depth * depth).sqrt();
    for t in 0..frames {
        let target_gate = if f0[t] > 0.0 { 1.0f32 } else { 0.0f32 };
        let start = t * hop;
        if (target_gate - prev_gate).abs() > 0.0 {
            for i in 0..hop {
                let g = if i < ramp {
                    prev_gate + (target_gate - prev_gate) * ((i as f32 + 0.5) / ramp as f32)
                } else {
                    target_gate
                };
                let d = depth * g;
                let rms_inv = 1.0 / (1.0 + 0.5 * d * d).sqrt();
                out[start + i] *= (1.0 + d * (phases[start + i] + phase_offset).cos()) * rms_inv;
            }
        } else if target_gate > 0.0 {
            for i in 0..hop {
                out[start + i] *= (1.0 + depth * (phases[start + i] + phase_offset).cos()) * full_rms_inv;
            }
        }
        prev_gate = target_gate;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::film::test_helpers::{AlignedBuf, build_tiny_film, build_tiny_trunk};

    fn estimate_f0_autocorr(samples: &[f32], sample_rate: f32, min_hz: f32, max_hz: f32) -> f32 {
        let min_lag = (sample_rate / max_hz).floor() as usize;
        let max_lag = (sample_rate / min_hz).ceil().min((samples.len() / 2) as f32) as usize;
        let n = samples.len();
        let mean = samples.iter().copied().sum::<f32>() / n as f32;
        let centered: Vec<f32> = samples.iter().map(|&s| s - mean).collect();
        let mut best_lag = min_lag;
        let mut best_corr = f32::NEG_INFINITY;
        for lag in min_lag..=max_lag {
            let mut num = 0.0f32;
            let mut e1 = 0.0f32;
            let mut e2 = 0.0f32;
            for i in 0..(n - lag) {
                let a = centered[i];
                let b = centered[i + lag];
                num += a * b;
                e1 += a * a;
                e2 += b * b;
            }
            let denom = (e1 * e2).sqrt().max(1e-12);
            let corr = num / denom;
            if corr > best_corr {
                best_corr = corr;
                best_lag = lag;
            }
        }
        sample_rate / best_lag as f32
    }

    #[test]
    fn vocoder_f0_identity_is_bit_exact_with_synthesize_with_film() {
        let trunk_buf = AlignedBuf::from_bytes(&build_tiny_trunk(None).build());
        let model = Model::new(&trunk_buf.read_gguf().unwrap()).unwrap();
        let film_buf = AlignedBuf::from_bytes(&build_tiny_film("v", 0, (4, 4, 4, 4), false, false, true, 3).build());
        let adapter = FilmAdapter::new(&film_buf.read_gguf().unwrap(), &model.config).unwrap();

        let ids = [1, 50, 12, 51, 20, 2];
        let stress = [0, 1, 1, 3, 3, 0];
        let opts = Options { voice: 0, speed: 1.0, pitch_shift: 0.0, pitch_range: 1.0, seed: 19 };

        let baseline = model
            .synthesize_with_film::<String>(&ids, &stress, &opts, Some(&adapter), None, None, Ok)
            .unwrap();
        let controlled = model
            .synthesize_with_film_and_controls::<String>(
                &ids,
                &stress,
                &opts,
                Some(&adapter),
                None,
                None,
                Ok,
                |f0, _| Ok(f0.to_vec()),
            )
            .unwrap();

        assert_eq!(baseline.durations, controlled.durations);
        assert_eq!(baseline.f0, controlled.f0);
        assert_eq!(baseline.audio, controlled.audio);
    }

    #[test]
    fn vocoder_f0_constant_c4_tracks_target_pitch_and_mutes_unvoiced_frames() {
        let trunk_buf = AlignedBuf::from_bytes(&build_tiny_trunk(None).build());
        let model = Model::new(&trunk_buf.read_gguf().unwrap()).unwrap();
        let ids = [1, 12, 2];
        let stress = [0, 1, 0];
        let opts = Options { voice: 0, speed: 1.0, pitch_shift: 0.0, pitch_range: 1.0, seed: 7 };
        let c4 = 261.6256f32;
        // Zero external noise so harmonic fundamental frequency is measured directly.
        let total_frames = 4 + 48 + 4;
        let zero_noise = vec![0.0f32; total_frames * model.config.hop];

        let out = model
            .synthesize_with_film_and_controls::<String>(
                &ids,
                &stress,
                &opts,
                None,
                Some(&zero_noise),
                None,
                |_| Ok(vec![4, 48, 4]),
                |net_f0, durs| {
                    assert_eq!(durs, &[4, 48, 4]);
                    assert_eq!(net_f0.len(), total_frames);
                    let mut f0 = vec![0.0f32; total_frames];
                    for slot in &mut f0[4..52] {
                        *slot = c4;
                    }
                    Ok(f0)
                },
            )
            .unwrap();

        assert_eq!(out.f0.len(), total_frames);
        assert_eq!(out.f0[0], 0.0);
        assert!((out.f0[20] - c4).abs() < 1e-4);
        assert!(out.audio.iter().all(|v| v.is_finite()));

        // Measure steady interior of the vowel at C4.
        let start = 12 * model.config.hop;
        let end = 44 * model.config.hop;
        let measured_hz = estimate_f0_autocorr(&out.audio[start..end], model.config.sample_rate, 120.0, 500.0);
        assert!(
            (measured_hz - c4).abs() < 4.0,
            "expected fundamental near C4 ({c4} Hz), measured {measured_hz} Hz"
        );

        // Full-unvoiced override with zero noise must produce near-zero output.
        let silent = model
            .synthesize_with_film_and_controls::<String>(
                &ids,
                &stress,
                &opts,
                None,
                Some(&zero_noise),
                None,
                |_| Ok(vec![4, 48, 4]),
                |net_f0, _| Ok(vec![0.0f32; net_f0.len()]),
            )
            .unwrap();
        let max_abs = silent.audio.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(max_abs < 1e-6, "unvoiced override with zero noise should be silent, got {max_abs}");
    }

    #[test]
    fn vocoder_f0_rejects_wrong_length_or_non_finite() {
        let trunk_buf = AlignedBuf::from_bytes(&build_tiny_trunk(None).build());
        let model = Model::new(&trunk_buf.read_gguf().unwrap()).unwrap();
        let ids = [1, 12, 2];
        let stress = [0, 1, 0];
        let opts = Options { voice: 0, speed: 1.0, pitch_shift: 0.0, pitch_range: 1.0, seed: 1 };

        let err_len = model
            .synthesize_with_film_and_controls::<String>(&ids, &stress, &opts, None, None, None, Ok, |_, _| Ok(vec![200.0]))
            .err()
            .expect("wrong length must error");
        assert!(err_len.contains("one frequency per frame"));

        let err_nan = model
            .synthesize_with_film_and_controls::<String>(&ids, &stress, &opts, None, None, None, Ok, |f0, _| {
                let mut v = f0.to_vec();
                v[0] = f32::NAN;
                Ok(v)
            })
            .err()
            .expect("NaN must error");
        assert!(err_nan.contains("finite"));
    }

    #[test]
    fn sustain_vowel_relative_is_monotonic_and_stays_in_sweet_spot() {
        for count in [21usize, 32, 56, 90] {
            let vals: Vec<f32> = (0..count).map(|k| sustain_vowel_relative(k, count)).collect();
            for pair in vals.windows(2) {
                assert!(pair[0] < pair[1], "count={count}: {} not < {}", pair[0], pair[1]);
            }
            assert!(vals[0] > 0.05 && vals[3] < 0.32);
            for &mid in &vals[4..count - 4] {
                assert!(mid > 0.32 && mid < 0.68, "count={count}: mid={mid}");
            }
            assert!(vals[count - 4] > 0.68 && vals[count - 1] < 0.95);
        }
    }

    #[test]
    fn vocoder_f0_none_speak_mode_ignores_sustain_mapping_even_on_long_vowel() {
        let trunk_buf = AlignedBuf::from_bytes(&build_tiny_trunk(None).build());
        let model = Model::new(&trunk_buf.read_gguf().unwrap()).unwrap();
        let ids = [1, 12, 2];
        let stress = [0, 1, 0];
        let opts = Options { voice: 0, speed: 1.0, pitch_shift: 0.0, pitch_range: 1.0, seed: 11 };
        let long_durs = [4usize, 48, 4];

        let speak = model
            .synthesize_with_film::<String>(&ids, &stress, &opts, None, None, None, |_| Ok(long_durs.to_vec()))
            .unwrap();
        let (staged, _) = model.stages_with_film(&ids, &stress, &opts, None, None, None, Some(&long_durs)).unwrap();
        assert_eq!(speak.audio, staged.audio, "Speak mode must remain bit-exact on long vowels");

        let sung = model
            .synthesize_with_film_and_controls::<String>(
                &ids,
                &stress,
                &opts,
                None,
                None,
                None,
                |_| Ok(long_durs.to_vec()),
                |f0, _| Ok(f0.to_vec()),
            )
            .unwrap();
        assert_ne!(speak.audio, sung.audio, "Singing mode must engage ASR place mapping for count > 20 vowels");
        assert!(sung.audio.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn retimed_onto_its_own_frames_is_the_spoken_audio() {
        let trunk_buf = AlignedBuf::from_bytes(&build_tiny_trunk(None).build());
        let model = Model::new(&trunk_buf.read_gguf().unwrap()).unwrap();
        let (ids, stress) = ([1, 50, 12, 51, 20, 2], [0, 1, 1, 3, 3, 0]);
        let opts = Options { voice: 0, speed: 1.0, pitch_shift: 0.0, pitch_range: 1.0, seed: 19 };
        let spoken = model.synthesize_with_film::<String>(&ids, &stress, &opts, None, None, None, Ok).unwrap();
        let same = model
            .synthesize_retimed::<String>(&ids, &stress, &opts, None, Ok, |durations, energy| {
                assert_eq!(energy.len(), durations.iter().sum::<usize>());
                Ok(Retimed { source: (0..energy.len()).map(|t| t as f32).collect(), f0: spoken.f0.clone(), durations: durations.to_vec() })
            })
            .unwrap();
        assert_eq!(spoken.audio, same.audio);
        assert_eq!(spoken.durations, same.durations);
    }

    #[test]
    fn retimed_holds_a_vowel_longer_than_it_was_spoken_and_refuses_what_does_not_add_up() {
        let trunk_buf = AlignedBuf::from_bytes(&build_tiny_trunk(None).build());
        let model = Model::new(&trunk_buf.read_gguf().unwrap()).unwrap();
        let (ids, stress) = ([1, 12, 2], [0, 1, 0]);
        let opts = Options { voice: 0, speed: 1.0, pitch_shift: 0.0, pitch_range: 1.0, seed: 7 };
        let sing = |source: Vec<f32>, f0: Vec<f32>, durations: Vec<usize>| {
            model.synthesize_retimed::<String>(&ids, &stress, &opts, None, |_| Ok(vec![4, 8, 4]), |_, _| Ok(Retimed { source, f0, durations }))
        };
        let held: Vec<f32> = (0..4).map(|t| t as f32).chain((0..60).map(|_| 7.5)).chain((12..16).map(|t| t as f32)).collect();
        let out = sing(held.clone(), vec![220.0; 68], vec![4, 60, 4]).unwrap();
        assert_eq!(out.audio.len(), 68 * model.config.hop);
        assert!(out.audio.iter().all(|v| v.is_finite()));
        assert!(sing(held.clone(), vec![220.0; 67], vec![4, 60, 4]).is_err());
        assert!(sing(held.clone(), vec![220.0; 68], vec![4, 59, 4]).is_err());
        assert!(sing(held, vec![f32::NAN; 68], vec![4, 60, 4]).is_err());
    }

    #[test]
    fn retimed_with_options_defaults_are_bit_exact_and_overrides_work() {
        let trunk_buf = AlignedBuf::from_bytes(&build_tiny_trunk(None).build());
        let model = Model::new(&trunk_buf.read_gguf().unwrap()).unwrap();
        let (ids, stress) = ([1, 50, 12, 51, 20, 2], [0, 1, 1, 3, 3, 0]);
        let opts = Options { voice: 0, speed: 1.0, pitch_shift: 0.0, pitch_range: 1.0, seed: 19 };

        let base = model
            .synthesize_retimed::<String>(&ids, &stress, &opts, None, Ok, |durations, energy| {
                let n = energy.len();
                Ok(Retimed { source: (0..n).map(|t| t as f32).collect(), f0: vec![300.0; n], durations: durations.to_vec() })
            })
            .unwrap();
        let opt_default = model
            .synthesize_retimed_with_options::<String>(
                &ids,
                &stress,
                &opts,
                None,
                Ok,
                None::<fn(&[usize], &[f32]) -> Result<Vec<f32>, String>>,
                |durations, energy| {
                    let n = energy.len();
                    Ok(Retimed { source: (0..n).map(|t| t as f32).collect(), f0: vec![300.0; n], durations: durations.to_vec() })
                },
                RetimeOptions::default(),
            )
            .unwrap();
        assert_eq!(base.audio, opt_default.audio);

        // Technique 1: acoustic_lf0 override changes acoustic output cleanly.
        let with_ac_lf0 = model
            .synthesize_retimed_with_options::<String>(
                &ids,
                &stress,
                &opts,
                None,
                Ok,
                Some(|_durs: &[usize], spoken_lf0: &[f32]| Ok(vec![0.45f32; spoken_lf0.len()])),
                |durations, energy| {
                    let n = energy.len();
                    Ok(Retimed { source: (0..n).map(|t| t as f32).collect(), f0: vec![300.0; n], durations: durations.to_vec() })
                },
                RetimeOptions::default(),
            )
            .unwrap();
        assert_ne!(base.audio, with_ac_lf0.audio);
        assert!(with_ac_lf0.audio.iter().all(|v| v.is_finite()));

        // Technique 2: glottal_noise_mod changes noise branch cleanly while staying finite.
        let with_glottal = model
            .synthesize_retimed_with_options::<String>(
                &ids,
                &stress,
                &opts,
                None,
                Ok,
                None::<fn(&[usize], &[f32]) -> Result<Vec<f32>, String>>,
                |durations, energy| {
                    let n = energy.len();
                    Ok(Retimed { source: (0..n).map(|t| t as f32).collect(), f0: vec![300.0; n], durations: durations.to_vec() })
                },
                RetimeOptions { glottal_noise_mod: 0.5, glottal_phase_offset: 0.0 },
            )
            .unwrap();
        assert_ne!(base.audio, with_glottal.audio);
        assert!(with_glottal.audio.iter().all(|v| v.is_finite()));

        // Validation: wrong length and NaN in acoustic_lf0 must error.
        let err_len = model.synthesize_retimed_with_options::<String>(
            &ids,
            &stress,
            &opts,
            None,
            Ok,
            Some(|_: &[usize], _: &[f32]| Ok(vec![0.0])),
            |durations, energy| {
                let n = energy.len();
                Ok(Retimed { source: (0..n).map(|t| t as f32).collect(), f0: vec![300.0; n], durations: durations.to_vec() })
            },
            RetimeOptions::default(),
        );
        assert!(err_len.is_err());

        let err_nan = model.synthesize_retimed_with_options::<String>(
            &ids,
            &stress,
            &opts,
            None,
            Ok,
            Some(|_: &[usize], spoken_lf0: &[f32]| Ok(vec![f32::NAN; spoken_lf0.len()])),
            |durations, energy| {
                let n = energy.len();
                Ok(Retimed { source: (0..n).map(|t| t as f32).collect(), f0: vec![300.0; n], durations: durations.to_vec() })
            },
            RetimeOptions::default(),
        );
        assert!(err_nan.is_err());
    }

    #[test]
    fn glottal_noise_modulation_preserves_rms_and_leaves_unvoiced_untouched() {
        let hop = 256usize;
        let frames = 200usize;
        let mut f0 = vec![261.63f32; frames];
        for slot in &mut f0[..20] {
            *slot = 0.0;
        }
        let (_, phases) = pulse_train_with_phase(&vec![261.63f32; frames], 24_000.0, hop, 0.45);
        let noise = gaussian(frames * hop, 42);
        let modulated = modulate_glottal_noise(&noise, &phases, &f0, hop, 0.65, 0.0);

        // Unvoiced frames [0..20) must be bit-exact untouched.
        assert_eq!(&noise[..20 * hop], &modulated[..20 * hop]);

        // Voiced frames [22..frames) must preserve RMS closely.
        let start = 22 * hop;
        let rms_in = (noise[start..].iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / (noise.len() - start) as f64).sqrt();
        let rms_out = (modulated[start..].iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / (modulated.len() - start) as f64).sqrt();
        assert!((rms_in - rms_out).abs() / rms_in < 0.02, "rms_in={rms_in}, rms_out={rms_out}");
    }
}
