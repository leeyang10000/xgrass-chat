//! CTC greedy decode and SenseVoice tag cleanup.

/// Turn an ONNX logits tensor into row-major `[time, vocab]`.
///
/// SenseVoice prepends 4 prompt frames (language / event / emotion / textnorm),
/// so the CTC time axis is `T_in + 4`, not the LFR feature length. Splitting
/// the buffer by the input length yields a bogus vocab stride and garbage text.
pub fn unpack_ctc_logits(
    dims: &[i64],
    data: &[f32],
    vocab_hint: usize,
) -> Result<(Vec<f32>, usize, usize), String> {
    if dims.iter().any(|&d| d < 0) {
        return Err(format!("logits have a dynamic dim {dims:?}"));
    }
    let dims: Vec<usize> = dims.iter().map(|&d| d as usize).collect();
    let numel = dims
        .iter()
        .try_fold(1usize, |acc, &d| acc.checked_mul(d))
        .ok_or_else(|| format!("logits shape {dims:?} overflows"))?;
    if numel != data.len() {
        return Err(format!(
            "logits shape {dims:?} has {numel} elements, buffer has {}",
            data.len()
        ));
    }
    if numel == 0 {
        return Err("logits are empty".into());
    }

    let axes: Vec<usize> = dims.iter().copied().filter(|&d| d > 1).collect();
    if axes.is_empty() {
        return Err("logits are scalar".into());
    }
    if axes.len() == 1 {
        let n = axes[0];
        if vocab_hint == 0 || n % vocab_hint != 0 {
            return Err(format!(
                "cannot split 1-d logits ({n}) with vocab {vocab_hint}"
            ));
        }
        return Ok((data.to_vec(), n / vocab_hint, vocab_hint));
    }

    let last = *axes.last().unwrap();
    if vocab_hint > 0 && last != vocab_hint {
        if axes[0] == vocab_hint && axes.len() == 2 {
            let vocab = vocab_hint;
            let time = axes[1];
            return Ok((transpose_vt(data, vocab, time), time, vocab));
        }
        if let Some(v_idx) = axes.iter().position(|&d| d == vocab_hint) {
            if v_idx == 0 && axes.len() == 2 {
                let vocab = vocab_hint;
                let time = axes[1];
                return Ok((transpose_vt(data, vocab, time), time, vocab));
            }
        }
    }

    let vocab = last;
    let time: usize = axes[..axes.len() - 1].iter().product();
    if time.saturating_mul(vocab) != numel {
        return Err(format!("cannot interpret logits shape {dims:?}"));
    }
    Ok((data.to_vec(), time, vocab))
}

fn transpose_vt(data: &[f32], vocab: usize, time: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; time * vocab];
    for v in 0..vocab {
        for t in 0..time {
            out[t * vocab + v] = data[v * time + t];
        }
    }
    out
}

/// Argmax → collapse repeats → drop `blank_id`.
pub fn ctc_greedy_decode(logits: &[f32], time: usize, vocab: usize, blank_id: usize) -> Vec<usize> {
    if time == 0 || vocab == 0 || logits.len() < time * vocab {
        return Vec::new();
    }
    let mut ids = Vec::with_capacity(time);
    let mut prev: Option<usize> = None;
    for t in 0..time {
        let row = &logits[t * vocab..(t + 1) * vocab];
        let mut best = 0usize;
        let mut best_v = f32::NEG_INFINITY;
        for (i, &v) in row.iter().enumerate() {
            if v > best_v {
                best_v = v;
                best = i;
            }
        }
        if prev != Some(best) {
            if best != blank_id {
                ids.push(best);
            }
            prev = Some(best);
        }
    }
    ids
}

/// Map CTC ids through `tokens.json` pieces and strip SenseVoice tags.
pub fn tokens_to_text(ids: &[usize], tokens: &[String]) -> String {
    let mut pieces = String::new();
    for &id in ids {
        if let Some(token) = tokens.get(id) {
            pieces.push_str(token);
        }
    }
    let joined = pieces.replace('▁', " ").replace(' ', " ");
    strip_sensevoice_tags(&joined)
}

pub fn strip_sensevoice_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("<|") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 2..].find("|>") {
            rest = &rest[start + 2 + end + 2..];
        } else {
            rest = &rest[start + 2..];
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::{ctc_greedy_decode, strip_sensevoice_tags, tokens_to_text, unpack_ctc_logits};

    #[test]
    fn ctc_collapses_repeats_and_blank() {
        // vocab 3, blank 0. Frames: 1,1,0,2,2
        let logits = [
            0.0, 5.0, 0.0, // 1
            0.0, 4.0, 0.0, // 1
            9.0, 0.0, 0.0, // 0 blank
            0.0, 0.0, 3.0, // 2
            0.0, 0.0, 2.0, // 2
        ];
        assert_eq!(ctc_greedy_decode(&logits, 5, 3, 0), vec![1, 2]);
    }

    #[test]
    fn tags_and_sentencepiece_underscore() {
        let tokens = vec![
            "<blank>".into(),
            "▁hello".into(),
            "<|zh|>".into(),
            "▁world".into(),
        ];
        let text = tokens_to_text(&[2, 1, 3], &tokens);
        assert_eq!(text, "hello world");
        assert_eq!(
            strip_sensevoice_tags("<|en|><|NEUTRAL|><|Speech|>The boy."),
            "The boy."
        );
    }

    #[test]
    fn unpack_uses_output_time_including_prompt_frames() {
        let t_in = 50usize;
        let t_out = t_in + 4;
        let vocab = 16usize;
        let mut data = vec![0.0f32; t_out * vocab];
        // Last prompt-adjusted frame peaks on class 3.
        data[(t_out - 1) * vocab + 3] = 9.0;
        let (logits, time, v) =
            unpack_ctc_logits(&[1, t_out as i64, vocab as i64], &data, vocab).unwrap();
        assert_eq!(time, t_out);
        assert_eq!(v, vocab);
        assert_eq!(logits.len(), t_out * vocab);
        assert_eq!(ctc_greedy_decode(&logits, time, v, 0), vec![3]);
        // The old `len / t_in` split invents a non-vocab stride.
        assert_ne!(data.len() / t_in, vocab);
    }

    #[test]
    fn unpack_transposes_vocab_major_layout() {
        let time = 4usize;
        let vocab = 3usize;
        // Stored as [vocab, time]: row v=1 is 10 on every frame.
        let mut data = vec![0.0f32; vocab * time];
        for t in 0..time {
            data[1 * time + t] = 10.0;
        }
        let (logits, got_t, got_v) =
            unpack_ctc_logits(&[1, vocab as i64, time as i64], &data, vocab).unwrap();
        assert_eq!((got_t, got_v), (time, vocab));
        assert_eq!(ctc_greedy_decode(&logits, got_t, got_v, 0), vec![1]);
    }
}
