//! Runtime user pronunciation dictionary for `zh_frontend`.
//!
//! Parses and validates user-supplied Hanzi phrase -> numbered pinyin rules at the boundary
//! so `g2p` can apply longest-match overrides before `jieba` segmentation with zero overhead
//! when empty.

use std::collections::HashMap;

use crate::g2p::is_hanzi_char;
use crate::lexicon::OpenCcT2S;
use crate::symbols::{parse_pinyin, ParsedSyllable};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserDictEntry {
    pub syllables: Vec<ParsedSyllable>,
    pub no_sandhi: bool,
}

#[derive(Debug, Default, Clone)]
pub struct UserDict {
    entries: HashMap<String, UserDictEntry>,
    max_phrase_chars: usize,
}

impl UserDict {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn contains(&self, phrase: &str) -> bool {
        self.entries.contains_key(phrase)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.max_phrase_chars = 0;
    }

    pub fn insert(&mut self, phrase: String, entry: UserDictEntry) {
        self.max_phrase_chars = self.max_phrase_chars.max(entry.syllables.len());
        self.entries.insert(phrase, entry);
    }

    /// Find the longest matching user-defined phrase starting at `chars[start]`.
    pub fn longest_match(&self, chars: &[char], start: usize) -> Option<(usize, &UserDictEntry)> {
        if self.entries.is_empty() || start >= chars.len() {
            return None;
        }
        let max_len = self.max_phrase_chars.min(chars.len() - start);
        let mut buf = String::with_capacity(max_len * 3);
        let mut byte_ends = Vec::with_capacity(max_len + 1);
        byte_ends.push(0usize);
        for &ch in &chars[start..start + max_len] {
            buf.push(ch);
            byte_ends.push(buf.len());
        }
        for len in (1..=max_len).rev() {
            let key = &buf[..byte_ends[len]];
            if let Some(entry) = self.entries.get(key) {
                return Some((len, entry));
            }
        }
        None
    }
}

/// Validate and parse a single `(phrase, pinyin)` rule into canonical Simplified Hanzi + syllables.
pub fn parse_rule(
    phrase: &str,
    pinyin: &str,
    no_sandhi: bool,
    opencc: &OpenCcT2S,
) -> Result<(String, UserDictEntry), String> {
    let trimmed_phrase = phrase.trim();
    if trimmed_phrase.is_empty() {
        return Err("phrase must not be empty".to_string());
    }
    let orig_chars: Vec<char> = trimmed_phrase.chars().collect();
    if let Some(&bad) = orig_chars.iter().find(|&&ch| !is_hanzi_char(ch)) {
        return Err(format!(
            "invalid character {bad:?} in phrase {trimmed_phrase:?}: expected Hanzi characters only"
        ));
    }

    let converted = opencc.convert(trimmed_phrase);
    let key = if converted.chars().count() == orig_chars.len()
        && converted.chars().all(is_hanzi_char)
    {
        converted
    } else {
        trimmed_phrase.to_string()
    };
    let key_chars: Vec<char> = key.chars().collect();

    let raw_syllables: Vec<&str> = pinyin.split_whitespace().collect();
    if raw_syllables.len() != key_chars.len() {
        return Err(format!(
            "syllable count mismatch for {trimmed_phrase:?}: expected {}, got {}",
            key_chars.len(),
            raw_syllables.len()
        ));
    }

    let mut syllables = Vec::with_capacity(key_chars.len());
    for (&ch, &tok) in key_chars.iter().zip(raw_syllables.iter()) {
        let parsed = if ch == '儿' && tok.eq_ignore_ascii_case("r5") {
            parse_pinyin("er5")
        } else {
            parse_pinyin(tok)
        };
        match parsed {
            Some(syl) => syllables.push(syl),
            None => {
                return Err(format!(
                    "invalid pinyin syllable {tok:?} for phrase {trimmed_phrase:?}"
                ));
            }
        }
    }

    Ok((
        key,
        UserDictEntry {
            syllables,
            no_sandhi,
        },
    ))
}

fn parse_literal_flag(flag: &str) -> Option<bool> {
    if flag.eq_ignore_ascii_case("literal")
        || flag.eq_ignore_ascii_case("no_sandhi")
        || flag == "!"
    {
        Some(true)
    } else {
        None
    }
}

/// Parse an entire user dictionary text blob atomically.
///
/// Format:
/// - Blank lines and `#` comments are ignored.
/// - `<phrase>\t<space-separated pinyin>[\tliteral|no_sandhi|!]`
/// - Or whitespace-separated `<phrase> <space-separated pinyin>[! | literal | no_sandhi]`
pub fn parse_dict_text(
    content: &str,
    opencc: &OpenCcT2S,
) -> Result<Vec<(String, UserDictEntry)>, String> {
    let mut parsed = Vec::new();

    for (idx, raw_line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let line = if idx == 0 {
            raw_line.trim_start_matches('\u{FEFF}').trim()
        } else {
            raw_line.trim()
        };
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let (phrase, raw_pinyin, mut no_sandhi) = if line.contains('\t') {
            let mut cols: Vec<&str> = line.split('\t').map(str::trim).collect();
            while cols.last().is_some_and(|s| s.is_empty()) {
                cols.pop();
            }
            match cols.as_slice() {
                [p, py] => (*p, *py, false),
                [p, py, flag] => {
                    let lit = parse_literal_flag(flag).ok_or_else(|| {
                        format!(
                            "line {line_no}: unknown third column {flag:?} (expected 'literal', 'no_sandhi', or '!')"
                        )
                    })?;
                    (*p, *py, lit)
                }
                _ => {
                    return Err(format!(
                        "line {line_no}: expected '<phrase>\\t<pinyin>[\\tliteral|no_sandhi]', got {line:?}"
                    ));
                }
            }
        } else {
            let Some((p, rest)) = line.split_once(char::is_whitespace) else {
                return Err(format!(
                    "line {line_no}: missing pinyin after phrase {line:?}"
                ));
            };
            (p.trim(), rest.trim(), false)
        };

        let mut pinyin = raw_pinyin.trim();
        if let Some(stripped) = pinyin.strip_suffix('!') {
            no_sandhi = true;
            pinyin = stripped.trim();
        } else if let Some((head, tail)) = pinyin.rsplit_once(char::is_whitespace) {
            if parse_literal_flag(tail).is_some() {
                no_sandhi = true;
                pinyin = head.trim();
            }
        }

        let rule = parse_rule(phrase, pinyin, no_sandhi, opencc)
            .map_err(|e| format!("line {line_no}: {e}"))?;
        parsed.push(rule);
    }

    Ok(parsed)
}
