//! WAV decode, linear resample, and PCM helpers.

use crate::TARGET_SAMPLE_RATE;

/// Decode a canonical RIFF WAVE (PCM16 or IEEE float32, mono or stereo).
pub fn decode_wav(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("audio is not a RIFF WAVE file".into());
    }
    let mut offset = 12;
    let mut format = 1u16;
    let mut channels = 1u16;
    let mut sample_rate = TARGET_SAMPLE_RATE;
    let mut bits = 16u16;
    let mut data: Option<&[u8]> = None;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        let start = offset + 8;
        let end = start.saturating_add(size);
        if end > bytes.len() {
            return Err("WAVE chunk is truncated".into());
        }
        if id == b"fmt " {
            if size < 16 {
                return Err("WAVE fmt chunk is too small".into());
            }
            format = u16::from_le_bytes(bytes[start..start + 2].try_into().unwrap());
            channels = u16::from_le_bytes(bytes[start + 2..start + 4].try_into().unwrap());
            sample_rate = u32::from_le_bytes(bytes[start + 4..start + 8].try_into().unwrap());
            bits = u16::from_le_bytes(bytes[start + 14..start + 16].try_into().unwrap());
        } else if id == b"data" {
            data = Some(&bytes[start..end]);
        }
        offset = end + (size % 2);
    }
    let data = data.ok_or_else(|| "WAVE file has no data chunk".to_string())?;
    if channels == 0 || sample_rate == 0 {
        return Err("WAVE fmt is invalid".into());
    }
    let samples = match (format, bits) {
        (1, 16) => {
            if data.len() % 2 != 0 {
                return Err("PCM16 WAVE data is truncated".into());
            }
            data.chunks_exact(2)
                .map(|chunk| i16::from_le_bytes([chunk[0], chunk[1]]) as f32 / 32768.0)
                .collect::<Vec<_>>()
        }
        (3, 32) => {
            if data.len() % 4 != 0 {
                return Err("float WAVE data is truncated".into());
            }
            data.chunks_exact(4)
                .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
                .collect::<Vec<_>>()
        }
        _ => {
            return Err(format!(
                "unsupported WAVE format (format={format}, bits={bits})"
            ))
        }
    };
    let channels = channels as usize;
    let mono = if channels == 1 {
        samples
    } else {
        samples
            .chunks(channels)
            .map(|frame| frame.iter().copied().sum::<f32>() / channels as f32)
            .collect()
    };
    Ok((mono, sample_rate.max(1)))
}

pub fn pcm_f32_from_i16(samples: &[i16]) -> Vec<f32> {
    samples.iter().map(|&s| s as f32 / 32768.0).collect()
}

/// Linear resample `samples` from `from_rate` to `to_rate`.
pub fn resample_linear(samples: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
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

/// Encode f32 PCM in [-1, 1] as 16-bit mono WAV.
pub fn encode_pcm16_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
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

#[cfg(test)]
mod tests {
    use super::{decode_wav, encode_pcm16_wav, resample_linear};

    #[test]
    fn wav_roundtrip_pcm16_mono() {
        let wav = encode_pcm16_wav(&[0.0, 0.5, -0.5], 16_000);
        let (samples, rate) = decode_wav(&wav).expect("decode");
        assert_eq!(rate, 16_000);
        assert_eq!(samples.len(), 3);
        assert!((samples[1] - 0.5).abs() < 0.01);
    }

    #[test]
    fn resample_doubles_length_when_halving_rate() {
        let src = vec![0.0, 1.0, 0.0, -1.0];
        let out = resample_linear(&src, 16_000, 8_000);
        assert_eq!(out.len(), 2);
    }
}
