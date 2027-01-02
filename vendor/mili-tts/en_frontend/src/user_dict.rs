//! Runtime user pronunciation dictionary for `en_frontend`.
//!
//! Validates `<word>\t<ARPAbet phones>` overrides at the boundary so `tn` and `EnFrontend`
//! can resolve user rules before built-in overrides, CMUdict, acronyms, and OOV rules
//! with zero overhead when empty.

use std::collections::HashMap;

use crate::symbols::{parse_arpa_phone, Phone};

#[derive(Debug, Default, Clone)]
pub struct UserDict {
    entries: HashMap<String, Vec<Phone>>,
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
    pub fn lookup(&self, lower: &str) -> Option<&[Phone]> {
        self.entries.get(lower).map(Vec::as_slice)
    }

    pub fn insert(&mut self, key: String, phones: Vec<Phone>) {
        self.entries.insert(key, phones);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Validate and parse a single `(word, arpa)` override into a lowercase key and `Vec<Phone>`.
pub fn parse_rule(word: &str, arpa: &str) -> Result<(String, Vec<Phone>), String> {
    let trimmed = word.trim();
    if trimmed.is_empty() {
        return Err("word must not be empty".to_string());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(format!("word {trimmed:?} must not contain whitespace"));
    }
    if !trimmed.bytes().any(|b| b.is_ascii_alphabetic()) {
        return Err(format!(
            "word {trimmed:?} must contain at least one ASCII letter"
        ));
    }

    let key = trimmed.to_ascii_lowercase();
    let tokens: Vec<&str> = arpa.split_whitespace().collect();
    if tokens.is_empty() {
        return Err(format!("missing ARPAbet phones for word {trimmed:?}"));
    }

    let mut phones = Vec::with_capacity(tokens.len());
    for tok in tokens {
        match parse_arpa_phone(tok) {
            Some(p) => phones.push(p),
            None => {
                return Err(format!(
                    "invalid ARPAbet phone {tok:?} for word {trimmed:?} (vowels require stress 0/1/2; consonants take no digit)"
                ));
            }
        }
    }

    Ok((key, phones))
}

/// Parse an entire English user dictionary text blob atomically.
///
/// Format:
/// - Blank lines and `#` comments are ignored.
/// - `<word>\t<space-separated ARPAbet phones>` (or whitespace separator if no tab).
pub fn parse_dict_text(content: &str) -> Result<Vec<(String, Vec<Phone>)>, String> {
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

        let (word, arpa) = if line.contains('\t') {
            let mut cols: Vec<&str> = line.split('\t').map(str::trim).collect();
            while cols.last().is_some_and(|s| s.is_empty()) {
                cols.pop();
            }
            match cols.as_slice() {
                [w, a] => (*w, *a),
                _ => {
                    return Err(format!(
                        "line {line_no}: expected '<word>\\t<ARPAbet phones>', got {line:?}"
                    ));
                }
            }
        } else {
            let Some((w, rest)) = line.split_once(char::is_whitespace) else {
                return Err(format!(
                    "line {line_no}: missing ARPAbet phones after word {line:?}"
                ));
            };
            (w.trim(), rest.trim())
        };

        let rule = parse_rule(word, arpa).map_err(|e| format!("line {line_no}: {e}"))?;
        parsed.push(rule);
    }

    Ok(parsed)
}
