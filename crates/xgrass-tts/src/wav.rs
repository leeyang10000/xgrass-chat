//! 16-bit PCM WAV encoding for mili-tts 24 kHz (or model-reported) mono audio.

/// Encodes `samples` as a canonical little-endian 16-bit PCM WAV.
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
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(&pcm);
    out
}

#[cfg(test)]
mod tests {
    use super::encode_pcm16_wav;

    #[test]
    fn wav_header_matches_pcm16_mono() {
        let wav = encode_pcm16_wav(&[0.0, 0.5, -0.5], 24_000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[22..24], 1u16.to_le_bytes());
        assert_eq!(&wav[24..28], 24_000u32.to_le_bytes());
        assert_eq!(&wav[34..36], 16u16.to_le_bytes());
        assert_eq!(wav.len(), 44 + 6);
    }
}
