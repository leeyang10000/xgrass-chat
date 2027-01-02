//! CTC greedy decode and SenseVoice tag cleanup.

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
    use super::{ctc_greedy_decode, strip_sensevoice_tags, tokens_to_text};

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
        let tokens = vec!["<blank>".into(), "▁hello".into(), "<|zh|>".into(), "▁world".into()];
        let text = tokens_to_text(&[2, 1, 3], &tokens);
        assert_eq!(text, "hello world");
        assert_eq!(
            strip_sensevoice_tags("<|en|><|NEUTRAL|><|Speech|>The boy."),
            "The boy."
        );
    }
}
