//! Kaldi-style 80-bin log-mel FBANK used by FunASR SenseVoice.

use rustfft::num_complex::Complex;
use rustfft::FftPlanner;

const SAMPLE_RATE: u32 = 16_000;
const FRAME_LENGTH: usize = 400; // 25 ms
const FRAME_SHIFT: usize = 160; // 10 ms
const N_FFT: usize = 512;
const N_MELS: usize = 80;
const PREEMPH: f32 = 0.97;
const LOW_FREQ: f32 = 20.0;
const HIGH_FREQ: f32 = 8_000.0;

/// Compute 80-dim log-mel FBANK. `waveform` is PCM scale (float ≈ int16).
pub fn compute_fbank(waveform: &[f32]) -> Vec<Vec<f32>> {
    if waveform.len() < FRAME_LENGTH {
        return Vec::new();
    }
    let n_frames = (waveform.len() - FRAME_LENGTH) / FRAME_SHIFT + 1;
    let filters = mel_filterbank();
    let window = hamming(FRAME_LENGTH);
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N_FFT);
    let mut frames = Vec::with_capacity(n_frames);
    for i in 0..n_frames {
        let start = i * FRAME_SHIFT;
        let mut frame: Vec<f32> = waveform[start..start + FRAME_LENGTH].to_vec();
        let mean = frame.iter().sum::<f32>() / frame.len() as f32;
        for sample in &mut frame {
            *sample -= mean;
        }
        for j in (1..frame.len()).rev() {
            frame[j] -= PREEMPH * frame[j - 1];
        }
        frame[0] -= PREEMPH * frame[0];
        for (sample, w) in frame.iter_mut().zip(window.iter()) {
            *sample *= *w;
        }
        let mut buf = vec![Complex::new(0.0, 0.0); N_FFT];
        for (idx, sample) in frame.iter().enumerate() {
            buf[idx].re = *sample;
        }
        fft.process(&mut buf);
        let n_bins = N_FFT / 2 + 1;
        let mut power = vec![0.0f32; n_bins];
        for (k, bin) in power.iter_mut().enumerate() {
            let c = buf[k];
            *bin = c.re * c.re + c.im * c.im;
        }
        let mut mel = vec![0.0f32; N_MELS];
        for (m, filter) in filters.iter().enumerate() {
            let mut energy = 0.0f32;
            for (k, weight) in filter.iter().enumerate() {
                energy += power[k] * *weight;
            }
            mel[m] = (energy.max(1.0e-10)).ln();
        }
        frames.push(mel);
    }
    frames
}

fn hamming(n: usize) -> Vec<f32> {
    if n <= 1 {
        return vec![1.0; n];
    }
    let denom = (n - 1) as f32;
    (0..n)
        .map(|i| 0.54 - 0.46 * (2.0 * std::f32::consts::PI * i as f32 / denom).cos())
        .collect()
}

fn hz_to_mel(hz: f32) -> f32 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

fn mel_to_hz(mel: f32) -> f32 {
    700.0 * ((mel / 1127.0).exp() - 1.0)
}

fn mel_filterbank() -> Vec<Vec<f32>> {
    let n_bins = N_FFT / 2 + 1;
    let fft_bin_width = SAMPLE_RATE as f32 / N_FFT as f32;
    let mel_low = hz_to_mel(LOW_FREQ);
    let mel_high = hz_to_mel(HIGH_FREQ);
    let mel_delta = (mel_high - mel_low) / (N_MELS as f32 + 1.0);
    let mut filters = vec![vec![0.0f32; n_bins]; N_MELS];
    for m in 0..N_MELS {
        let left = mel_to_hz(mel_low + m as f32 * mel_delta);
        let center = mel_to_hz(mel_low + (m as f32 + 1.0) * mel_delta);
        let right = mel_to_hz(mel_low + (m as f32 + 2.0) * mel_delta);
        for k in 0..n_bins {
            let freq = fft_bin_width * k as f32;
            if freq > left && freq < right {
                filters[m][k] = if freq <= center {
                    (freq - left) / (center - left).max(1.0e-6)
                } else {
                    (right - freq) / (right - center).max(1.0e-6)
                };
            }
        }
    }
    filters
}

#[cfg(test)]
mod tests {
    use super::compute_fbank;

    #[test]
    fn silence_yields_frames_with_eighty_bins() {
        let wave = vec![0.0f32; 16_000];
        let feats = compute_fbank(&wave);
        assert!(!feats.is_empty());
        assert_eq!(feats[0].len(), 80);
    }
}
