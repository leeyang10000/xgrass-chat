//! Shared TTS knobs and place FX, applied after any engine produces PCM.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    #[serde(alias = "none", alias = "nearby")]
    None,
    Phone,
    Cave,
    Horn,
}

impl Place {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Phone => "phone",
            Self::Cave => "cave",
            Self::Horn => "horn",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "phone" => Self::Phone,
            "cave" => Self::Cave,
            "horn" => Self::Horn,
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mix {
    pub pitch: f32,
    pub range: f32,
    pub tract: f32,
    pub speed: f32,
    pub cord: f32,
    pub air: f32,
    pub shake: f32,
    pub crowd: u32,
    pub place: Place,
}

impl Default for Mix {
    fn default() -> Self {
        Self::plain()
    }
}

impl Mix {
    pub fn plain() -> Self {
        Self {
            pitch: 0.0,
            range: 1.0,
            tract: 1.0,
            speed: 1.0,
            cord: 1.0,
            air: 1.0,
            shake: 0.0,
            crowd: 1,
            place: Place::None,
        }
    }

    pub fn clamp(mut self) -> Self {
        self.pitch = self.pitch.clamp(-18.0, 18.0);
        self.range = self.range.clamp(0.0, 2.5);
        self.tract = self.tract.clamp(0.65, 1.5);
        self.speed = self.speed.clamp(0.5, 2.0);
        self.cord = self.cord.clamp(0.0, 1.5);
        self.air = self.air.clamp(0.0, 4.0);
        self.shake = self.shake.clamp(0.0, 4.0);
        self.crowd = self.crowd.clamp(1, 30);
        self
    }

    pub fn from_json(value: &serde_json::Value) -> Self {
        let mut mix = Self::plain();
        if let Some(number) = value.get("pitch").and_then(json_f32) {
            mix.pitch = number;
        }
        if let Some(number) = value.get("range").and_then(json_f32) {
            mix.range = number;
        }
        if let Some(number) = value.get("tract").and_then(json_f32) {
            mix.tract = number;
        }
        if let Some(number) = value.get("speed").and_then(json_f32) {
            mix.speed = number;
        }
        if let Some(number) = value.get("cord").and_then(json_f32) {
            mix.cord = number;
        }
        if let Some(number) = value.get("air").and_then(json_f32) {
            mix.air = number;
        }
        if let Some(number) = value.get("shake").and_then(json_f32) {
            mix.shake = number;
        }
        if let Some(number) = value.get("crowd").and_then(json_u32) {
            mix.crowd = number;
        }
        if let Some(place) = value.get("place").and_then(serde_json::Value::as_str) {
            mix.place = Place::parse(place);
        }
        mix.clamp()
    }

    pub fn parse(raw: Option<&str>) -> Option<Self> {
        let raw = raw.map(str::trim).filter(|value| !value.is_empty())?;
        let value: serde_json::Value = serde_json::from_str(raw).ok()?;
        Some(Self::from_json(&value))
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "pitch": self.pitch,
            "range": self.range,
            "tract": self.tract,
            "speed": self.speed,
            "cord": self.cord,
            "air": self.air,
            "shake": self.shake,
            "crowd": self.crowd,
            "place": self.place.as_str(),
        })
    }

    /// `already_tuned` skips pitch/speed/tract/cord/air/shake (lvdou did those
    /// inside the vocoder). Crowd copies and place FX still run.
    pub fn apply(&self, pcm: &[f32], sample_rate: u32, already_tuned: bool) -> Vec<f32> {
        self.process(pcm.to_vec(), sample_rate, already_tuned)
    }

    pub(crate) fn process(
        &self,
        mut y: Vec<f32>,
        sample_rate: u32,
        already_tuned: bool,
    ) -> Vec<f32> {
        let sr = sample_rate.max(1);
        let input_len = y.len();
        if !already_tuned {
            if self.pitch != 0.0 {
                y = resample(&y, 2f32.powf(self.pitch / 12.0));
            }
            if self.speed != 1.0 || self.pitch != 0.0 {
                let target = (input_len as f64 / f64::from(self.speed.max(0.5))).round() as usize;
                y = resample_to_len(&y, target.max(1));
            }
            if self.tract != 1.0 {
                y = tract_tilt(&y, sr, self.tract);
            }
            if self.shake > 0.0 {
                y = vibrato(&y, sr, self.shake);
            }
            if self.cord != 1.0 || self.air != 1.0 {
                cord_air(&mut y, sr, self.cord, self.air);
            }
        }
        if self.crowd > 1 {
            y = crowd(&y, sr, self.crowd);
        }
        if self.place != Place::None {
            y = place(&y, sr, self.place);
        }
        y
    }
}

fn json_f32(value: &serde_json::Value) -> Option<f32> {
    value.as_f64().map(|number| number as f32)
}

fn json_u32(value: &serde_json::Value) -> Option<u32> {
    if let Some(number) = value.as_u64() {
        return u32::try_from(number).ok();
    }
    value
        .as_f64()
        .map(|number| number.round().clamp(1.0, 30.0) as u32)
}

fn resample(input: &[f32], ratio: f32) -> Vec<f32> {
    if input.is_empty() {
        return Vec::new();
    }
    let ratio = ratio.clamp(0.25, 4.0);
    let len = ((input.len() as f32) / ratio).round().max(1.0) as usize;
    resample_to_len(input, len)
}

fn resample_to_len(input: &[f32], len: usize) -> Vec<f32> {
    if input.is_empty() || len == 0 {
        return Vec::new();
    }
    if input.len() == len {
        return input.to_vec();
    }
    // Before downsampling, keep sibilants above the new Nyquist frequency
    // from folding back into the speech band (4th-order Butterworth).
    let filtered;
    let input = if len < input.len() {
        let cutoff = 0.45 * len as f32 / input.len() as f32;
        let low = biquad(input, 1.0, BiquadKind::Low, cutoff, 0.5412);
        filtered = biquad(&low, 1.0, BiquadKind::Low, cutoff, 1.3066);
        &filtered[..]
    } else {
        input
    };
    let mut out = vec![0.0; len];
    let scale = (input.len() - 1) as f64 / (len - 1).max(1) as f64;
    for (i, sample) in out.iter_mut().enumerate() {
        let at = i as f64 * scale;
        let lo = at.floor() as usize;
        let hi = (lo + 1).min(input.len() - 1);
        let t = (at - lo as f64) as f32;
        *sample = input[lo] * (1.0 - t) + input[hi] * t;
    }
    out
}

fn tract_tilt(pcm: &[f32], sample_rate: u32, tract: f32) -> Vec<f32> {
    if (tract - 1.0).abs() < 0.005 || pcm.is_empty() {
        return pcm.to_vec();
    }
    let sr = sample_rate.max(1) as f32;
    let freq = if tract > 1.0 { 2800.0 } else { 900.0 };
    let kind = if tract > 1.0 {
        BiquadKind::High
    } else {
        BiquadKind::Low
    };
    let amount = (tract - 1.0).abs().min(0.5);
    let wet = biquad(pcm, sr, kind, freq, 0.7);
    pcm.iter()
        .zip(wet.iter())
        .map(|(dry, filtered)| dry * (1.0 - amount) + filtered * amount)
        .collect()
}

fn vibrato(pcm: &[f32], sample_rate: u32, shake: f32) -> Vec<f32> {
    if shake <= 0.0 || pcm.len() < 8 {
        return pcm.to_vec();
    }
    let sr = sample_rate.max(1) as f32;
    let depth = (shake * 0.004 * sr).clamp(1.0, sr * 0.012);
    let mut out = vec![0.0; pcm.len()];
    for (i, sample) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let wob = (t * 2.0 * std::f32::consts::PI * 5.6).sin()
            + 0.4 * (t * 2.0 * std::f32::consts::PI * 8.5).sin();
        let src = i as f32 - depth * wob;
        let lo = src.floor().clamp(0.0, (pcm.len() - 1) as f32) as usize;
        let hi = (lo + 1).min(pcm.len() - 1);
        let frac = (src - lo as f32).clamp(0.0, 1.0);
        *sample = pcm[lo] * (1.0 - frac) + pcm[hi] * frac;
    }
    out
}

fn cord_air(pcm: &mut [f32], sample_rate: u32, cord: f32, air: f32) {
    // Mili and Zhima expose no separate breath track. A complementary split
    // keeps the original phase at unity and never synthesizes a noise floor.
    let cutoff = (3200.0 / sample_rate as f32).min(0.45);
    let k = (std::f32::consts::PI * cutoff).tan();
    let alpha = k / (1.0 + k);
    let highs = if air > 1.0 {
        1.0 + (air - 1.0) * 0.2
    } else {
        air
    };
    let mut state = 0.0;
    let mut peak = 0.0_f32;
    for sample in pcm.iter_mut() {
        let delta = (*sample - state) * alpha;
        let low = state + delta;
        state = low + delta;
        *sample = low * cord + (*sample - low) * highs;
        peak = peak.max(sample.abs());
    }
    if peak > 0.99 {
        let gain = 0.99 / peak;
        for sample in pcm {
            *sample *= gain;
        }
    }
}

fn hash01(i: u32) -> f32 {
    let x = ((i as f64) * 127.1 + 11.7).sin() * 43758.5453;
    (x - x.floor()) as f32
}

fn crowd(pcm: &[f32], sample_rate: u32, count: u32) -> Vec<f32> {
    let n = count.max(1);
    if n < 2 || pcm.is_empty() {
        return pcm.to_vec();
    }
    let sr = sample_rate.max(1);
    let extra = (sr as f32 * 0.3).round() as usize;
    let mut out = vec![0.0; pcm.len() + extra];
    add_at(&mut out, pcm, 0, 1.0);
    for k in 1..n {
        let delay = (hash01(k + 80) * 0.07 * sr as f32).round() as usize;
        let ratio = 2f32.powf((hash01(k) * 2.0 - 1.0) * 0.08);
        let copy = resample(pcm, ratio);
        add_at(&mut out, &copy, delay, 0.75);
    }
    let gain = 1.5 / (n as f32).sqrt();
    for sample in &mut out {
        *sample = (*sample * gain).tanh();
    }
    out
}

fn add_at(dst: &mut [f32], src: &[f32], at: usize, gain: f32) {
    for (i, sample) in src.iter().enumerate() {
        if let Some(slot) = dst.get_mut(at + i) {
            *slot += sample * gain;
        }
    }
}

#[derive(Clone, Copy)]
enum BiquadKind {
    Low,
    High,
}

fn biquad(input: &[f32], sample_rate: f32, kind: BiquadKind, freq: f32, q: f32) -> Vec<f32> {
    let sr = sample_rate.max(1.0);
    let w = 2.0 * std::f32::consts::PI * freq / sr;
    let c = w.cos();
    let a = w.sin() / 2.0 / q.max(0.1);
    let k = match kind {
        BiquadKind::Low => 1.0 - c,
        BiquadKind::High => 1.0 + c,
    };
    let den = 1.0 + a;
    let b0 = k / 2.0 / den;
    let b1 = match kind {
        BiquadKind::Low => k / den,
        BiquadKind::High => -k / den,
    };
    let a1 = -2.0 * c / den;
    let a2 = (1.0 - a) / den;
    let mut x1 = 0.0;
    let mut x2 = 0.0;
    let mut y1 = 0.0;
    let mut y2 = 0.0;
    let mut out = vec![0.0; input.len()];
    for (i, &x) in input.iter().enumerate() {
        let y = b0 * x + b1 * x1 + b0 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = x;
        y2 = y1;
        y1 = y;
        out[i] = y;
    }
    out
}

fn pad(pcm: &[f32], sample_rate: u32, sec: f32) -> Vec<f32> {
    let extra = ((sample_rate as f32) * sec).round() as usize;
    let mut out = vec![0.0; pcm.len() + extra];
    out[..pcm.len()].copy_from_slice(pcm);
    out
}

fn comb(input: &[f32], delay: usize, gain: f32, damp: f32) -> Vec<f32> {
    let mut out = vec![0.0; input.len()];
    let mut lp = 0.0;
    for i in 0..input.len() {
        let prev = if i >= delay { out[i - delay] } else { 0.0 };
        lp = prev * (1.0 - damp) + lp * damp;
        out[i] = input[i] + lp * gain;
    }
    out
}

fn place(pcm: &[f32], sample_rate: u32, kind: Place) -> Vec<f32> {
    let sr = sample_rate.max(1) as f32;
    match kind {
        Place::None => pcm.to_vec(),
        Place::Phone => {
            let y = biquad(pcm, sr, BiquadKind::High, 420.0, 0.707);
            let y = biquad(&y, sr, BiquadKind::High, 420.0, 0.707);
            let y = biquad(&y, sr, BiquadKind::Low, 3000.0, 0.707);
            let y = biquad(&y, sr, BiquadKind::Low, 3000.0, 0.707);
            y.into_iter().map(|v| (v * 4.0).tanh() * 0.5).collect()
        }
        Place::Cave => {
            let dry = pad(pcm, sample_rate, 1.8);
            let mut wet = vec![0.0; dry.len()];
            for (ms, gain) in [(43.7, 0.84), (51.1, 0.82), (58.9, 0.8), (67.3, 0.78)] {
                let delay = (ms * sr / 1000.0).round() as usize;
                let c = comb(&dry, delay, gain, 0.35);
                for (i, sample) in c.iter().enumerate() {
                    wet[i] += sample * 0.11;
                }
            }
            let echo = 4800.min(dry.len());
            for i in (0..dry.len()).rev() {
                let bounce = if i > echo { wet[i - echo] * 0.5 } else { 0.0 };
                wet[i] = (dry[i] * 0.7 + wet[i] + bounce).tanh();
            }
            wet
        }
        Place::Horn => {
            let y = biquad(pcm, sr, BiquadKind::High, 550.0, 0.707);
            let y = biquad(&y, sr, BiquadKind::Low, 3600.0, 0.707);
            let y: Vec<f32> = y.into_iter().map(|v| (v * 7.0).tanh() * 0.42).collect();
            let mut out = pad(&y, sample_rate, 1.1);
            let src = out.clone();
            for (sec, gain) in [(0.27, 0.42), (0.54, 0.24), (0.81, 0.12)] {
                let delay = (sec * sr).round() as usize;
                for i in delay..out.len() {
                    out[i] += src[i - delay] * gain;
                }
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Mix, Place};

    #[test]
    fn json_roundtrip_clamps() {
        let mix = Mix::from_json(&serde_json::json!({
            "pitch": 99,
            "crowd": 0,
            "place": "cave",
        }));
        assert_eq!(mix.pitch, 18.0);
        assert_eq!(mix.crowd, 1);
        assert_eq!(mix.place, Place::Cave);
        assert_eq!(mix.to_json()["place"], "cave");
    }

    #[test]
    fn neutral_mix_preserves_every_sample_including_quiet_tails() {
        let pcm = [0.0, 0.00003, -0.0002, 0.005, -0.08, 0.6, -0.99, 0.0];
        assert_eq!(Mix::plain().apply(&pcm, 24_000, false), pcm);
    }

    #[test]
    fn air_uses_existing_highs_without_adding_noise_to_a_steady_signal() {
        let mix = Mix {
            air: 4.0,
            ..Mix::plain()
        };
        let quiet = vec![0.0001; 1024];
        let out = mix.apply(&quiet, 24_000, false);
        assert!(out[64..].iter().all(|v| (v - 0.0001).abs() < 1e-8));
        let highs = [0.1, -0.1].repeat(512);
        let out = mix.apply(&highs, 24_000, false);
        assert!(out[64..].iter().all(|v| v.abs() > 0.1 && v.abs() < 0.2));
    }

    #[test]
    fn extreme_timbre_settings_do_not_clip_or_fill_silence() {
        let mix = Mix {
            cord: 1.5,
            air: 4.0,
            ..Mix::plain()
        };
        assert_eq!(mix.apply(&[0.0; 128], 24_000, false), [0.0; 128]);
        let out = mix.apply(&[0.95, -0.9, 0.98, -0.98], 24_000, false);
        assert!(out.iter().all(|v| v.abs() < 1.0));
    }

    #[test]
    fn faster_playback_rejects_folded_highs_but_keeps_speech() {
        let mix = Mix {
            speed: 2.0,
            ..Mix::plain()
        };
        let rms = |hz: f32| {
            let pcm: Vec<_> = (0..4800)
                .map(|i| (std::f32::consts::TAU * hz * i as f32 / 24_000.0).sin() * 0.5)
                .collect();
            let out = mix.apply(&pcm, 24_000, false);
            assert_eq!(out.len(), 2400);
            let steady = &out[64..];
            (steady.iter().map(|v| v * v).sum::<f32>() / steady.len() as f32).sqrt()
        };
        assert!(rms(1000.0) > 0.33);
        assert!(rms(9000.0) < 0.01);
    }

    #[test]
    fn place_keeps_samples_finite() {
        let pcm = vec![0.2f32; 2048];
        for place in [Place::None, Place::Phone, Place::Cave, Place::Horn] {
            let mut mix = Mix::plain();
            mix.place = place;
            let out = mix.apply(&pcm, 24_000, false);
            assert!(!out.is_empty());
            assert!(out.iter().all(|v| v.is_finite()));
        }
    }
}
