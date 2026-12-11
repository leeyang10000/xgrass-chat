//! FTS5 tokenization and query-side synonym expansion.
//!
//! Chinese text is indexed and queried as overlapping bigrams. HowNet and
//! WordNet originals under `data_dir/kb/` expand a query term with its
//! synonyms; language boundaries are never crossed, and tokens that look like
//! part numbers are left untouched.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use tracing::{info, warn};

/// Maximum synonyms written into one FTS `OR` group.
const MAX_OR: usize = 6;
/// Oversized synonym sets are treated as noise.
const MAX_GROUP: usize = 12;

const HOWNET_NAMES: &[&str] = &[
    "hownet.txt",
    "HowNet.txt",
    "openhownet.txt",
    "hownet.json",
    "HowNet.json",
];
const WORDNET_FILES: &[&str] = &["data.noun", "data.verb", "data.adj", "data.adv"];

/// Per-language synonym table loaded at startup.
#[derive(Debug, Clone, Default)]
pub struct Lexicon {
    zh: HashMap<String, Vec<String>>,
    en: HashMap<String, Vec<String>>,
    zh_max: usize,
}

impl Lexicon {
    /// Empty table: exact tokens and bigrams only.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Whether no synonym files were loaded.
    pub fn is_empty(&self) -> bool {
        self.zh.is_empty() && self.en.is_empty()
    }

    /// Read HowNet and WordNet originals from `data_dir`.
    pub fn load(data_dir: &Path) -> Self {
        let mut lexicon = Self::empty();
        let mut loaded = Vec::new();
        if let Some(path) = find_hownet(data_dir) {
            match load_hownet(&path) {
                Ok((zh, en)) => {
                    let zh_n = zh.len();
                    let en_n = en.len();
                    lexicon.add_groups(zh, true);
                    lexicon.add_groups(en, false);
                    loaded.push(format!("{} ({zh_n} zh / {en_n} en)", path.display()));
                }
                Err(error) => {
                    warn!(path = %path.display(), error = %error, "HowNet cannot be parsed")
                }
            }
        }
        if let Some(dir) = find_wordnet_dir(data_dir) {
            match load_wordnet(&dir) {
                Ok(groups) => {
                    let n = groups.len();
                    lexicon.add_groups(groups, false);
                    loaded.push(format!("{} ({n} synsets)", dir.display()));
                }
                Err(error) => {
                    warn!(path = %dir.display(), error = %error, "WordNet cannot be parsed")
                }
            }
        }
        if lexicon.is_empty() {
            warn!(
                path = %data_dir.display(),
                "no HowNet/WordNet found; keyword search uses exact tokens only"
            );
        } else {
            info!(
                zh = lexicon.zh.len(),
                en = lexicon.en.len(),
                sources = loaded.join("; "),
                "knowledge-base synonyms loaded"
            );
        }
        lexicon
    }

    fn add_groups(&mut self, groups: Vec<Vec<String>>, chinese: bool) {
        let table = if chinese { &mut self.zh } else { &mut self.en };
        for group in groups {
            if group.len() < 2 || group.len() > MAX_GROUP {
                continue;
            }
            for word in &group {
                let entry = table.entry(word.clone()).or_default();
                for synonym in &group {
                    if !entry.iter().any(|existing| existing == synonym) {
                        entry.push(synonym.clone());
                    }
                }
            }
        }
        if chinese {
            self.zh_max = self
                .zh
                .keys()
                .map(|word| word.chars().count())
                .max()
                .unwrap_or(0);
        }
    }
}

fn find_hownet(data_dir: &Path) -> Option<PathBuf> {
    HOWNET_NAMES
        .iter()
        .map(|name| data_dir.join(name))
        .find(|path| path.is_file())
}

fn find_wordnet_dir(data_dir: &Path) -> Option<PathBuf> {
    [
        data_dir.join("wordnet"),
        data_dir.join("wordnet").join("dict"),
        data_dir.join("dict"),
        data_dir.to_path_buf(),
    ]
    .into_iter()
    .find(|dir| dir.join("data.noun").is_file())
}

fn read_text(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    if let Ok(text) = std::str::from_utf8(&bytes) {
        return Ok(text.trim_start_matches('\u{feff}').to_owned());
    }
    let (decoded, _, had_errors) = encoding_rs::GB18030.decode(&bytes);
    if had_errors && decoded.chars().filter(|ch| *ch == '\u{FFFD}').count() > 32 {
        return Err("neither UTF-8 nor readable GB18030".into());
    }
    Ok(decoded.into_owned())
}

fn load_hownet(path: &Path) -> Result<(Vec<Vec<String>>, Vec<Vec<String>>), String> {
    let text = read_text(path)?;
    let trimmed = text.trim_start();
    let records = if trimmed.starts_with('[') || trimmed.starts_with('{') {
        parse_hownet_json(&text).unwrap_or_else(|_| parse_hownet_classic(&text))
    } else {
        parse_hownet_classic(&text)
    };
    Ok(groups_from_hownet(records))
}

fn parse_hownet_classic(text: &str) -> Vec<(String, String, String)> {
    let mut records = Vec::new();
    let mut wc = String::new();
    let mut we = String::new();
    let mut def = String::new();
    let mut flush = |wc: &mut String, we: &mut String, def: &mut String| {
        if wc.is_empty() && we.is_empty() {
            def.clear();
            return;
        }
        records.push((wc.clone(), we.clone(), def.clone()));
        wc.clear();
        we.clear();
        def.clear();
    };
    for raw in text.lines() {
        let mut line = raw.trim();
        if line.starts_with('{') && line.contains('=') {
            line = line.trim_start_matches('{');
        }
        if line.is_empty() || line == "}" {
            flush(&mut wc, &mut we, &mut def);
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value
            .split_once(" #")
            .map(|(left, _)| left)
            .unwrap_or(value)
            .trim();
        match key {
            "NO." | "NO" => flush(&mut wc, &mut we, &mut def),
            "W_C" => wc = value.to_owned(),
            "W_E" => we = value.to_owned(),
            "DEF" => def = value.to_owned(),
            _ => {}
        }
    }
    flush(&mut wc, &mut we, &mut def);
    records
}

fn json_word(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.trim().to_owned(),
        serde_json::Value::Object(map) => map
            .get("word")
            .or_else(|| map.get("W_C"))
            .or_else(|| map.get("W_E"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned(),
        _ => String::new(),
    }
}

fn parse_hownet_json(text: &str) -> Result<Vec<(String, String, String)>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("HowNet JSON: {error}"))?;
    let items = match &value {
        serde_json::Value::Array(items) => items.clone(),
        serde_json::Value::Object(map) => ["data", "senses", "items", "records"]
            .iter()
            .find_map(|key| map.get(*key).and_then(serde_json::Value::as_array).cloned())
            .ok_or_else(|| "HowNet JSON has no sense array".to_owned())?,
        _ => return Err("HowNet JSON root type is not supported".into()),
    };
    let mut records = Vec::new();
    for item in items {
        let Some(map) = item.as_object() else {
            continue;
        };
        let zh = map
            .get("W_C")
            .or_else(|| map.get("w_c"))
            .or_else(|| map.get("ch_word"))
            .or_else(|| map.get("zh"))
            .map(json_word)
            .unwrap_or_default();
        let en = map
            .get("W_E")
            .or_else(|| map.get("w_e"))
            .or_else(|| map.get("en_word"))
            .or_else(|| map.get("en"))
            .map(json_word)
            .unwrap_or_default();
        let def = map
            .get("DEF")
            .or_else(|| map.get("Def"))
            .or_else(|| map.get("def"))
            .or_else(|| map.get("sememes"))
            .map(|value| match value {
                serde_json::Value::String(text) => text.trim().to_owned(),
                other => other.to_string(),
            })
            .unwrap_or_default();
        records.push((zh, en, def));
    }
    Ok(records)
}

fn is_han_word(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    chars.len() >= 2 && chars.iter().copied().all(is_han)
}

fn is_en_word(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 2 || bytes.len() > 32 {
        return false;
    }
    bytes[0].is_ascii_alphabetic()
        && bytes[1..]
            .iter()
            .all(|ch| ch.is_ascii_alphabetic() || *ch == b'\'')
}

fn groups_from_hownet(
    records: Vec<(String, String, String)>,
) -> (Vec<Vec<String>>, Vec<Vec<String>>) {
    let mut zh_by_def: HashMap<String, HashSet<String>> = HashMap::new();
    let mut en_by_def: HashMap<String, HashSet<String>> = HashMap::new();
    for (zh, en, def) in records {
        if def.trim().is_empty() {
            continue;
        }
        if is_han_word(&zh) {
            zh_by_def.entry(def.clone()).or_default().insert(zh);
        }
        let en = en.to_ascii_lowercase();
        if is_en_word(&en) {
            en_by_def.entry(def).or_default().insert(en);
        }
    }
    (compact_groups(zh_by_def), compact_groups(en_by_def))
}

fn compact_groups(by_def: HashMap<String, HashSet<String>>) -> Vec<Vec<String>> {
    let mut seen: HashSet<Vec<String>> = HashSet::new();
    let mut groups = Vec::new();
    for members in by_def.into_values() {
        let mut words: Vec<String> = members.into_iter().collect();
        words.sort();
        if words.len() < 2 || words.len() > MAX_GROUP {
            continue;
        }
        if seen.insert(words.clone()) {
            groups.push(words);
        }
    }
    groups
}

fn load_wordnet(dir: &Path) -> Result<Vec<Vec<String>>, String> {
    let mut groups = Vec::new();
    let mut seen: HashSet<Vec<String>> = HashSet::new();
    let mut found = false;
    for name in WORDNET_FILES {
        let path = dir.join(name);
        if !path.is_file() {
            continue;
        }
        found = true;
        let text = read_text(&path)?;
        for line in text.lines() {
            let group = parse_wordnet_line(line);
            if group.len() < 2 {
                continue;
            }
            let mut key = group.clone();
            key.sort();
            if seen.insert(key) {
                groups.push(group);
            }
        }
    }
    if !found {
        return Err("no data.noun/verb/adj/adv".into());
    }
    Ok(groups)
}

fn parse_wordnet_line(line: &str) -> Vec<String> {
    let line = line.trim();
    if line.is_empty() || !line.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return Vec::new();
    }
    let left = line.split_once('|').map(|(left, _)| left).unwrap_or(line);
    let parts: Vec<&str> = left.split_whitespace().collect();
    if parts.len() < 5 {
        return Vec::new();
    }
    let Ok(count) = u32::from_str_radix(parts[3], 16) else {
        return Vec::new();
    };
    let mut lemmas = Vec::new();
    let mut index = 4usize;
    for _ in 0..count {
        if index >= parts.len() {
            break;
        }
        let mut word = parts[index].split('(').next().unwrap_or(parts[index]);
        word = word.trim();
        let word = word.replace('_', " ").to_ascii_lowercase();
        index += 2;
        if word.chars().count() < 2 || word.chars().any(|ch| ch.is_ascii_digit()) {
            continue;
        }
        if !lemmas.iter().any(|existing| existing == &word) {
            lemmas.push(word);
        }
    }
    if lemmas.len() > MAX_GROUP {
        return Vec::new();
    }
    lemmas
}

/// Turn a user query into an FTS5 `MATCH` expression, or `None` when it holds
/// no usable token.
pub fn match_query(query: &str, lexicon: &Lexicon) -> Option<String> {
    let clauses = expand_query(query, lexicon);
    if clauses.is_empty() {
        return None;
    }
    Some(clauses.join(" AND "))
}

fn expand_query(query: &str, lexicon: &Lexicon) -> Vec<String> {
    let mut clauses = Vec::new();
    let mut latin = String::new();
    let mut han: Vec<char> = Vec::new();

    let flush_latin = |latin: &mut String, clauses: &mut Vec<String>| {
        if latin.is_empty() {
            return;
        }
        let word = latin.trim().to_lowercase();
        latin.clear();
        if word.is_empty() {
            return;
        }
        if let Some(clause) = latin_clause(&word, lexicon) {
            clauses.push(clause);
        }
    };
    let flush_han = |han: &mut Vec<char>, clauses: &mut Vec<String>| {
        if han.is_empty() {
            return;
        }
        clauses.extend(han_clauses(han, lexicon));
        han.clear();
    };

    for ch in query.chars() {
        if is_han(ch) {
            flush_latin(&mut latin, &mut clauses);
            han.push(ch);
        } else if ch.is_alphanumeric() || ch == '_' {
            flush_han(&mut han, &mut clauses);
            latin.push(ch);
        } else {
            flush_han(&mut han, &mut clauses);
            flush_latin(&mut latin, &mut clauses);
        }
    }
    flush_han(&mut han, &mut clauses);
    flush_latin(&mut latin, &mut clauses);
    clauses
}

fn latin_clause(word: &str, lexicon: &Lexicon) -> Option<String> {
    if skip_token(word) {
        return quote_tokens(&[word.to_owned()]);
    }
    let Some(group) = lexicon.en.get(word) else {
        return quote_tokens(&[word.to_owned()]);
    };
    or_clauses(word, group)
}

fn han_clauses(chars: &[char], lexicon: &Lexicon) -> Vec<String> {
    let mut clauses = Vec::new();
    let mut unmatched: Vec<char> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let remaining = chars.len() - index;
        let max = lexicon.zh_max.min(remaining);
        let mut hit: Option<(usize, String)> = None;
        if max >= 2 {
            for len in (2..=max).rev() {
                let word: String = chars[index..index + len].iter().collect();
                if skip_token(&word) {
                    continue;
                }
                if lexicon.zh.contains_key(&word) {
                    hit = Some((len, word));
                    break;
                }
            }
        }
        if let Some((len, word)) = hit {
            if !unmatched.is_empty() {
                clauses.extend(bigram_clauses(&unmatched));
                unmatched.clear();
            }
            if let Some(clause) = or_clauses(&word, &lexicon.zh[&word]) {
                clauses.push(clause);
            }
            index += len;
        } else {
            unmatched.push(chars[index]);
            index += 1;
        }
    }
    if !unmatched.is_empty() {
        clauses.extend(bigram_clauses(&unmatched));
    }
    clauses
}

fn bigram_clauses(chars: &[char]) -> Vec<String> {
    if chars.is_empty() {
        return Vec::new();
    }
    let text: String = chars.iter().collect();
    tokenize(&text)
        .into_iter()
        .filter_map(|token| quote_tokens(&[token]))
        .collect()
}

fn or_clauses(origin: &str, group: &[String]) -> Option<String> {
    let mut picked = pick_synonyms(origin, group);
    if !picked.iter().any(|word| word == origin) {
        picked.insert(0, origin.to_owned());
    }
    let mut parts = Vec::new();
    let mut seen = HashSet::new();
    for word in picked {
        let Some(clause) = quote_tokens(&tokenize(&word)) else {
            continue;
        };
        if seen.insert(clause.clone()) {
            parts.push(clause);
        }
    }
    if parts.is_empty() {
        return quote_tokens(&tokenize(origin));
    }
    if parts.len() == 1 {
        return Some(parts.remove(0));
    }
    Some(format!("({})", parts.join(" OR ")))
}

fn pick_synonyms(origin: &str, group: &[String]) -> Vec<String> {
    let origin_len = origin.chars().count();
    let mut rest: Vec<&String> = group
        .iter()
        .filter(|word| word.as_str() != origin)
        .collect();
    rest.sort_by_key(|word| {
        let len = word.chars().count();
        (len.abs_diff(origin_len), len, *word)
    });
    let mut out = vec![origin.to_owned()];
    for word in rest {
        if skip_token(word) {
            continue;
        }
        out.push(word.clone());
        if out.len() >= MAX_OR {
            break;
        }
    }
    out
}

fn skip_token(token: &str) -> bool {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() < 2 {
        return true;
    }
    token.chars().any(|ch| ch.is_ascii_digit() || ch == '-')
}

fn quote_tokens(tokens: &[String]) -> Option<String> {
    let tokens: Vec<String> = tokens
        .iter()
        .map(|token| token.trim())
        .filter(|token| !token.is_empty())
        .map(|token| format!("\"{}\"", token.replace('"', "\"\"")))
        .collect();
    if tokens.is_empty() {
        return None;
    }
    if tokens.len() == 1 {
        return Some(tokens[0].clone());
    }
    Some(format!("({})", tokens.join(" AND ")))
}

/// Split text into FTS tokens: ASCII words plus overlapping CJK bigrams.
pub fn tokenize(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut latin = String::new();
    let mut han: Vec<char> = Vec::new();

    let flush_latin = |latin: &mut String, out: &mut Vec<String>| {
        if latin.is_empty() {
            return;
        }
        let word = latin.trim().to_lowercase();
        latin.clear();
        if !word.is_empty() {
            out.push(word);
        }
    };
    let flush_han = |han: &mut Vec<char>, out: &mut Vec<String>| {
        if han.is_empty() {
            return;
        }
        if han.len() == 1 {
            out.push(han[0].to_string());
        } else {
            for pair in han.windows(2) {
                out.push(pair.iter().collect::<String>());
            }
        }
        han.clear();
    };

    for ch in text.chars() {
        if is_han(ch) {
            flush_latin(&mut latin, &mut out);
            han.push(ch);
        } else if ch.is_alphanumeric() || ch == '_' {
            flush_han(&mut han, &mut out);
            latin.push(ch);
        } else {
            flush_han(&mut han, &mut out);
            flush_latin(&mut latin, &mut out);
        }
    }
    flush_han(&mut han, &mut out);
    flush_latin(&mut latin, &mut out);
    out
}

/// Text written into FTS: original word order with CJK bigrams.
pub fn index_text(text: &str) -> String {
    tokenize(text).join(" ")
}

/// Config for the FTS tokenizer.
pub const FTS_TOKENIZE: &str = "unicode61";

pub(crate) fn is_han(ch: char) -> bool {
    matches!(ch as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
}

/// A readable excerpt around the first query hit, measured in characters.
pub fn human_snippet(body: &str, query: &str) -> String {
    const BEFORE: usize = 30;
    const WINDOW: usize = 120;
    let chars: Vec<char> = body.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    let anchor = snippet_anchor(&chars, query).unwrap_or(0);
    let start = anchor.saturating_sub(BEFORE);
    let end = (start + WINDOW).min(chars.len());
    let raw: String = chars[start..end].iter().collect();
    let mut text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if start > 0 {
        text.insert(0, '…');
    }
    if end < chars.len() {
        text.push('…');
    }
    text
}

fn snippet_anchor(chars: &[char], query: &str) -> Option<usize> {
    let tokens = tokenize(query);
    let mut best: Option<usize> = None;
    for minimum in [2usize, 1] {
        for token in &tokens {
            if token.chars().count() < minimum {
                continue;
            }
            if let Some(at) = find_chars(chars, token) {
                best = Some(best.map_or(at, |current| current.min(at)));
            }
        }
        if best.is_some() {
            break;
        }
    }
    best
}

fn find_chars(hay: &[char], needle: &str) -> Option<usize> {
    let needle: Vec<char> = needle.chars().collect();
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    hay.windows(needle.len())
        .position(|window| window == needle.as_slice())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOWNET_FIXTURE: &str = "\
NO.=1
W_C=维修
W_E=repair
DEF={repair|修理}

NO.=2
W_C=修理
W_E=fix
DEF={repair|修理}

NO.=3
W_C=检修
W_E=mending
DEF={repair|修理}

NO.=4
W_C=手册
W_E=manual
DEF={document|文档}

NO.=5
W_C=指南
W_E=handbook
DEF={document|文档}
";

    const WORDNET_FIXTURE: &str =
        "00001740 03 n 02 repair 0 fix 0 000 | restore to sound condition\n";

    fn fixture() -> Lexicon {
        let mut lexicon = Lexicon::empty();
        let (zh, en) = groups_from_hownet(parse_hownet_classic(HOWNET_FIXTURE));
        lexicon.add_groups(zh, true);
        lexicon.add_groups(en, false);
        lexicon.add_groups(vec![parse_wordnet_line(WORDNET_FIXTURE)], false);
        lexicon
    }

    #[test]
    fn cjk_uses_overlapping_bigrams() {
        assert_eq!(tokenize("零件号AB-12"), vec!["零件", "件号", "ab", "12"]);
        assert_eq!(tokenize("零件"), vec!["零件"]);
        assert_eq!(tokenize("件"), vec!["件"]);
    }

    #[test]
    fn chinese_or_includes_synonym() {
        let query = match_query("修理", &fixture()).unwrap();
        assert!(query.contains("\"维修\""), "{query}");
        assert!(query.contains("\"修理\""), "{query}");
        assert!(query.contains(" OR "), "{query}");
    }

    #[test]
    fn english_or_includes_synonym() {
        let query = match_query("repair", &fixture()).unwrap();
        assert!(query.contains("\"fix\""), "{query}");
        assert!(query.contains("\"repair\""), "{query}");
    }

    #[test]
    fn mixed_query_stays_in_language() {
        let query = match_query("repair 手册", &fixture()).unwrap();
        assert!(query.contains("\"fix\""), "{query}");
        assert!(
            query.contains("\"手册\"") || query.contains("\"指南\""),
            "{query}"
        );
        assert!(!query.contains("修理"), "{query}");
        assert!(!query.contains("维修"), "{query}");
    }

    #[test]
    fn part_numbers_are_not_expanded() {
        let lexicon = fixture();
        assert_eq!(
            match_query("零件号AB-12", &lexicon).unwrap(),
            "\"零件\" AND \"件号\" AND \"ab\" AND \"12\""
        );
        assert_eq!(match_query("E401", &lexicon).unwrap(), "\"e401\"");
        let query = match_query("error E401", &lexicon).unwrap();
        assert!(!query.contains(" OR "), "{query}");
        assert!(query.contains("\"e401\""), "{query}");
    }

    #[test]
    fn empty_lexicon_matches_plain_bigrams() {
        assert_eq!(
            match_query("零件号", &Lexicon::empty()).unwrap(),
            "\"零件\" AND \"件号\""
        );
        assert!(match_query("  ,.;  ", &Lexicon::empty()).is_none());
    }

    #[test]
    fn human_snippet_keeps_contiguous_chinese() {
        let body = format!(
            "{}本次升级先确认设备已连接电源，固件升级过程中不要断电。{}",
            "前置说明。".repeat(20),
            "后续步骤。".repeat(40)
        );
        let snippet = human_snippet(&body, "固件升级");
        assert!(snippet.contains("固件升级过程中不要断电"), "{snippet}");
        assert!(!snippet.contains("固件 件升"), "{snippet}");
        assert!(snippet.starts_with('…'));
        assert!(snippet.ends_with('…'));
        assert_eq!(human_snippet("固件升级失败", "固件升级"), "固件升级失败");
    }

    #[test]
    fn load_parses_original_files() {
        let dir = std::env::temp_dir().join(format!("xgrass-kb-syn-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("wordnet")).unwrap();
        fs::write(dir.join("hownet.txt"), HOWNET_FIXTURE).unwrap();
        fs::write(dir.join("wordnet").join("data.noun"), WORDNET_FIXTURE).unwrap();
        let lexicon = Lexicon::load(&dir);
        let zh = match_query("修理", &lexicon).unwrap();
        assert!(zh.contains("\"维修\""), "{zh}");
        let en = match_query("repair", &lexicon).unwrap();
        assert!(en.contains("\"fix\""), "{en}");
        assert!(en.contains("\"mending\""), "{en}");
        let _ = fs::remove_dir_all(&dir);
    }
}
