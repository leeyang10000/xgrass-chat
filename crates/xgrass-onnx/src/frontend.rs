//! FunASR LFR splicing and CMVN (`am.mvn`).

#[derive(Debug, Clone)]
pub struct Cmvn {
    pub shift: Vec<f32>,
    pub scale: Vec<f32>,
}

fn parse_bracket_block(text: &str) -> Option<(Vec<f32>, usize)> {
    let start = text.find('[')?;
    let after = &text[start + 1..];
    let end = after.find(']')?;
    let values: Vec<f32> = after[..end]
        .split_whitespace()
        .filter_map(|token| token.parse::<f32>().ok())
        .collect();
    if values.is_empty() {
        return None;
    }
    Some((values, start + 1 + end + 1))
}

fn vector_after_tag(text: &str, tag: &str) -> Option<Vec<f32>> {
    let needle = format!("<{tag}>");
    let start = text.find(&needle)?;
    parse_bracket_block(&text[start + needle.len()..]).map(|(values, _)| values)
}

fn all_stat_blocks(text: &str) -> Vec<Vec<f32>> {
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some((values, consumed)) = parse_bracket_block(rest) {
        if values.len() > 1 {
            blocks.push(values);
        }
        rest = &rest[consumed.min(rest.len())..];
    }
    blocks
}

/// Load FunASR `am.mvn`. Real files start with a Splice `[ 0 ]` then
/// `<AddShift>` / `<Rescale>` vectors of equal width (560 for SenseVoice).
pub fn load_cmvn(text: &str) -> Result<Cmvn, String> {
    let tagged = match (
        vector_after_tag(text, "AddShift"),
        vector_after_tag(text, "Rescale"),
    ) {
        (Some(shift), Some(scale)) => Some((shift, scale)),
        _ => None,
    };
    let (shift, scale) = if let Some(pair) = tagged {
        pair
    } else {
        let blocks = all_stat_blocks(text);
        if blocks.len() < 2 {
            return Err("am.mvn is missing AddShift/Rescale statistics".into());
        }
        (blocks[0].clone(), blocks[1].clone())
    };
    if shift.len() != scale.len() {
        return Err("am.mvn shift and scale dimensions do not match".into());
    }
    Ok(Cmvn { shift, scale })
}

/// FunASR LFR: window `lfr_m` frames, hop `lfr_n`, left-pad first frame.
pub fn apply_lfr(inputs: &[Vec<f32>], lfr_m: usize, lfr_n: usize) -> Vec<Vec<f32>> {
    if inputs.is_empty() || lfr_m == 0 || lfr_n == 0 {
        return Vec::new();
    }
    if lfr_m == 1 && lfr_n == 1 {
        return inputs.to_vec();
    }
    let dim = inputs[0].len();
    let t = inputs.len();
    let t_lfr = t.div_ceil(lfr_n);
    let left = (lfr_m.saturating_sub(1)) / 2;
    let mut padded = Vec::with_capacity(t + left);
    for _ in 0..left {
        padded.push(inputs[0].clone());
    }
    padded.extend(inputs.iter().cloned());
    let t_pad = padded.len();
    let mut out = Vec::with_capacity(t_lfr);
    for i in 0..t_lfr {
        let start = i * lfr_n;
        let mut frame = Vec::with_capacity(lfr_m * dim);
        if start < t_pad && lfr_m <= t_pad.saturating_sub(start) {
            for row in &padded[start..start + lfr_m] {
                frame.extend_from_slice(row);
            }
        } else {
            let available = t_pad.saturating_sub(start);
            for row in &padded[start..t_pad] {
                frame.extend_from_slice(row);
            }
            let pad_n = lfr_m.saturating_sub(available);
            let last = padded.last().cloned().unwrap_or_else(|| vec![0.0; dim]);
            for _ in 0..pad_n {
                frame.extend_from_slice(&last);
            }
        }
        out.push(frame);
    }
    out
}

pub fn apply_cmvn(frames: &mut [Vec<f32>], cmvn: &Cmvn) {
    let dim = cmvn.shift.len().min(cmvn.scale.len());
    for frame in frames {
        let n = frame.len().min(dim);
        for i in 0..n {
            frame[i] = (frame[i] + cmvn.shift[i]) * cmvn.scale[i];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_cmvn, apply_lfr, load_cmvn, Cmvn};

    #[test]
    fn lfr_window_seven_hop_six() {
        let frames: Vec<Vec<f32>> = (0..12).map(|i| vec![i as f32]).collect();
        let out = apply_lfr(&frames, 7, 6);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].len(), 7);
        // Left pad three copies of frame 0, then 0..3 → 0,0,0,0,1,2,3
        assert_eq!(out[0], vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn cmvn_parses_two_bracket_blocks() {
        let text = r#"
<Nnet>
<AddShift> [ -1.5 0.5 ]
<Rescale> [ 2.0 0.5 ]
</Nnet>
"#;
        let cmvn = load_cmvn(text).expect("parse");
        assert_eq!(cmvn.shift, vec![-1.5, 0.5]);
        assert_eq!(cmvn.scale, vec![2.0, 0.5]);
        let mut frames = vec![vec![1.0, 1.0]];
        apply_cmvn(&mut frames, &cmvn);
        assert!((frames[0][0] - (-0.5) * 2.0).abs() < 1e-5);
    }

    #[test]
    fn cmvn_skips_splice_and_reads_addshift_rescale() {
        let text = r#"
<Nnet>
<Splice> 2 2
[ 0 ]
<AddShift> 2 2
<LearnRateCoef> 0 [ -1.5 0.5 ]
<Rescale> 2 2
<LearnRateCoef> 0 [ 2.0 0.5 ]
</Nnet>
"#;
        let cmvn = load_cmvn(text).expect("parse");
        assert_eq!(cmvn.shift, vec![-1.5, 0.5]);
        assert_eq!(cmvn.scale, vec![2.0, 0.5]);
    }

    #[test]
    fn empty_lfr_is_empty() {
        let empty: Vec<Vec<f32>> = Vec::new();
        assert!(apply_lfr(&empty, 7, 6).is_empty());
        let _ = Cmvn {
            shift: vec![],
            scale: vec![],
        };
    }
}
