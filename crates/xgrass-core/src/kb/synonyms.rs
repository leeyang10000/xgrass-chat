//! FTS5 tokenization and query-side synonym expansion.
//!
//! Chinese text is indexed and queried as overlapping bigrams. HowNet and
//! WordNet originals under `data_dir/kb/` expand a query term with its
//! synonyms; a built-in copy of both dictionaries is used by default and as a
//! per-source fallback. Language boundaries are never crossed, and tokens that
//! look like part numbers are left untouched.

mod embedded;
#[cfg(feature = "kb-synonyms-generator")]
pub mod generator;
mod manifest;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tracing::{info, warn};

use self::manifest::{HowNetLangStats, HowNetStats, SentinelPair, WordNetFileStats};

/// Maximum synonyms written into one FTS `OR` group.
const MAX_OR: usize = 6;
/// Oversized synonym sets are treated as noise.
const MAX_GROUP: usize = 12;
/// Upper bound for one decompressed embedded resource.
const MAX_EMBEDDED_BYTES: usize = 16 * 1024 * 1024;

const HOWNET_NAMES: &[&str] = &[
    "hownet.txt",
    "HowNet.txt",
    "openhownet.txt",
    "hownet.json",
    "HowNet.json",
];
const WORDNET_FILES: &[&str] = &["data.noun", "data.verb", "data.adj", "data.adv"];

type SynonymGroup = Arc<[String]>;
type SynonymMap = HashMap<String, Vec<SynonymGroup>>;
type HownetGroups = (Vec<Vec<String>>, Vec<Vec<String>>);

/// WordNet part-of-speech files in stable order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WordNetPos {
    Noun = 0,
    Verb = 1,
    Adj = 2,
    Adv = 3,
}

impl WordNetPos {
    pub(crate) const ALL: [WordNetPos; 4] = [
        WordNetPos::Noun,
        WordNetPos::Verb,
        WordNetPos::Adj,
        WordNetPos::Adv,
    ];

    pub(crate) const fn index(self) -> usize {
        self as usize
    }

    pub(crate) const fn file(self) -> &'static str {
        match self {
            WordNetPos::Noun => "data.noun",
            WordNetPos::Verb => "data.verb",
            WordNetPos::Adj => "data.adj",
            WordNetPos::Adv => "data.adv",
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            WordNetPos::Noun => "noun",
            WordNetPos::Verb => "verb",
            WordNetPos::Adj => "adj",
            WordNetPos::Adv => "adv",
        }
    }
}

/// Per-language synonym table loaded at startup.
///
/// Tables are immutable shared maps. A lexicon normally holds one HowNet table
/// and one to five WordNet tables per language, so cached embedded tables and
/// per-part external tables can be combined without copying the dictionaries.
#[derive(Debug, Clone, Default)]
pub struct Lexicon {
    zh: Vec<Arc<SynonymMap>>,
    en: Vec<Arc<SynonymMap>>,
    zh_max: usize,
}

impl Lexicon {
    /// Empty table: exact tokens and bigrams only.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Whether no synonym source is active.
    pub fn is_empty(&self) -> bool {
        self.zh.iter().all(|table| table.is_empty()) && self.en.iter().all(|table| table.is_empty())
    }

    /// Number of distinct Chinese words with synonyms.
    pub fn zh_word_count(&self) -> usize {
        unique_word_count(&self.zh)
    }

    /// Number of distinct English words with synonyms.
    pub fn en_word_count(&self) -> usize {
        unique_word_count(&self.en)
    }

    /// Effective loader for `data_dir/kb`: external HowNet/WordNet originals
    /// take priority per source (and per WordNet part of speech), with the
    /// built-in dictionaries filling missing or unusable sources.
    pub fn load(data_dir: &Path) -> Arc<Self> {
        load_detailed(data_dir).lexicon
    }

    #[cfg(any(test, feature = "kb-synonyms-generator"))]
    fn add_groups(&mut self, groups: Vec<Vec<String>>, chinese: bool) {
        let table = table_from_groups(groups);
        if table.is_empty() {
            return;
        }
        if chinese {
            let max = zh_max_of(&table);
            self.push_zh_table(Arc::new(table), max);
        } else {
            self.en.push(Arc::new(table));
        }
    }

    fn push_zh_table(&mut self, table: Arc<SynonymMap>, zh_max: usize) {
        if table.is_empty() {
            return;
        }
        self.zh_max = self.zh_max.max(zh_max);
        self.zh.push(table);
    }

    fn push_zh_map(&mut self, table: SynonymMap) {
        let max = zh_max_of(&table);
        self.push_zh_table(Arc::new(table), max);
    }

    fn push_en_table(&mut self, table: Arc<SynonymMap>) {
        if table.is_empty() {
            return;
        }
        self.en.push(table);
    }

    fn push_en_map(&mut self, table: SynonymMap) {
        if table.is_empty() {
            return;
        }
        self.en.push(Arc::new(table));
    }

    fn zh_group<'a>(&'a self, word: &str) -> Option<Vec<&'a str>> {
        collect_group(&self.zh, word)
    }

    fn en_group<'a>(&'a self, word: &str) -> Option<Vec<&'a str>> {
        collect_group(&self.en, word)
    }

    fn zh_contains(&self, word: &str) -> bool {
        self.zh.iter().any(|table| table.contains_key(word))
    }
}

fn collect_group<'a>(tables: &'a [Arc<SynonymMap>], word: &str) -> Option<Vec<&'a str>> {
    let mut out: Vec<&'a str> = Vec::new();
    for table in tables {
        let Some(groups) = table.get(word) else {
            continue;
        };
        for group in groups {
            for synonym in group.iter() {
                let synonym = synonym.as_str();
                if !out.contains(&synonym) {
                    out.push(synonym);
                }
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn unique_word_count(tables: &[Arc<SynonymMap>]) -> usize {
    let mut words: HashSet<&str> = HashSet::new();
    for table in tables {
        for word in table.keys() {
            words.insert(word.as_str());
        }
    }
    words.len()
}

fn zh_max_of(table: &SynonymMap) -> usize {
    table
        .keys()
        .map(|word| word.chars().count())
        .max()
        .unwrap_or(0)
}

/// Source selected for one dictionary part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Origin {
    External,
    Embedded,
    #[default]
    Unavailable,
}

/// Structured outcome used by logs and tests; not part of the query path.
#[derive(Debug, Clone, Default)]
pub(crate) struct LoadSummary {
    pub(crate) hownet_origin: Origin,
    pub(crate) wordnet_origins: [Origin; 4],
    pub(crate) zh_words: usize,
    pub(crate) en_words: usize,
    pub(crate) sources: Vec<String>,
    pub(crate) embedded_errors: Vec<String>,
}

pub(crate) struct LoadOutcome {
    pub(crate) lexicon: Arc<Lexicon>,
    pub(crate) summary: LoadSummary,
    pub(crate) elapsed: Duration,
}

fn load_detailed(data_dir: &Path) -> LoadOutcome {
    let external_hownet = find_hownet(data_dir);
    let external_wordnet = find_wordnet_dir(data_dir);
    let outcome = if external_hownet.is_none() && external_wordnet.is_none() {
        default_embedded_outcome()
    } else {
        load_mixed(external_hownet, external_wordnet)
    };
    log_load(
        data_dir,
        &outcome.lexicon,
        &outcome.summary,
        outcome.elapsed,
    );
    outcome
}

fn default_embedded_outcome() -> LoadOutcome {
    let start = Instant::now();
    let default = embedded::default_lexicon();
    let mut summary = LoadSummary {
        zh_words: default.zh_words,
        en_words: default.en_words,
        ..Default::default()
    };
    match &default.hownet {
        Ok(hownet) => {
            summary.hownet_origin = Origin::Embedded;
            summary.sources.push(format!(
                "hownet=embedded(zh_groups={},zh_words={},en_groups={},en_words={})",
                hownet.counts.zh_groups,
                hownet.counts.zh_words,
                hownet.counts.en_groups,
                hownet.counts.en_words
            ));
        }
        Err(error) => {
            warn!(source = "hownet", origin = "embedded", error = %error, "embedded HowNet unavailable");
            summary.embedded_errors.push(format!("hownet: {error}"));
        }
    }
    match &default.wordnet {
        Ok(wordnet) => {
            for pos in WordNetPos::ALL {
                let counts = wordnet.pos_counts(pos);
                summary.wordnet_origins[pos.index()] = Origin::Embedded;
                summary.sources.push(format!(
                    "wordnet.{}=embedded(groups={},words={})",
                    pos.label(),
                    counts.groups,
                    counts.words
                ));
            }
        }
        Err(error) => {
            warn!(source = "wordnet", origin = "embedded", error = %error, "embedded WordNet unavailable");
            summary.embedded_errors.push(format!("wordnet: {error}"));
        }
    }
    LoadOutcome {
        lexicon: default.lexicon.clone(),
        summary,
        elapsed: start.elapsed(),
    }
}

fn load_mixed(external_hownet: Option<PathBuf>, external_wordnet: Option<PathBuf>) -> LoadOutcome {
    let start = Instant::now();
    let mut lexicon = Lexicon::empty();
    let mut summary = LoadSummary {
        wordnet_origins: [Origin::Unavailable; 4],
        ..Default::default()
    };

    let mut hownet_loaded = false;
    if let Some(path) = external_hownet {
        match load_hownet(&path) {
            Ok((zh, en)) if !zh.is_empty() || !en.is_empty() => {
                let zh_groups = zh.len();
                let en_groups = en.len();
                let zh_map = table_from_groups(zh);
                let en_map = table_from_groups(en);
                let zh_words = zh_map.len();
                let en_words = en_map.len();
                lexicon.push_zh_map(zh_map);
                lexicon.push_en_map(en_map);
                summary.hownet_origin = Origin::External;
                summary.sources.push(format!(
                    "hownet=external(path={},zh_groups={zh_groups},zh_words={zh_words},en_groups={en_groups},en_words={en_words})",
                    path.display()
                ));
                hownet_loaded = true;
            }
            Ok(_) => {
                warn!(
                    source = "hownet",
                    origin = "external",
                    path = %path.display(),
                    reason = "no valid synonym groups after filtering",
                    "external HowNet ignored; falling back to embedded"
                );
            }
            Err(error) => {
                warn!(
                    source = "hownet",
                    origin = "external",
                    path = %path.display(),
                    error = %error,
                    "external HowNet failed to load; falling back to embedded"
                );
            }
        }
    }
    if !hownet_loaded {
        match embedded::hownet() {
            Ok(hownet) => {
                lexicon.push_zh_table(hownet.zh.clone(), hownet.zh_max);
                lexicon.push_en_table(hownet.en.clone());
                summary.hownet_origin = Origin::Embedded;
                summary.sources.push(format!(
                    "hownet=embedded(zh_groups={},zh_words={},en_groups={},en_words={})",
                    hownet.counts.zh_groups,
                    hownet.counts.zh_words,
                    hownet.counts.en_groups,
                    hownet.counts.en_words
                ));
            }
            Err(error) => {
                warn!(source = "hownet", origin = "embedded", error = %error, "embedded HowNet unavailable");
                summary.embedded_errors.push(format!("hownet: {error}"));
            }
        }
    }

    let mut embedded_wordnet: Option<Result<Arc<embedded::WordNetEmbedded>, String>> = None;
    for pos in WordNetPos::ALL {
        let mut loaded = false;
        if let Some(dir) = &external_wordnet {
            let path = dir.join(pos.file());
            if path.is_file() {
                match load_wordnet_file(&path) {
                    Ok(file) if !file.groups.is_empty() => {
                        let groups = file.groups.len();
                        let map = table_from_groups(file.groups);
                        let words = map.len();
                        lexicon.push_en_map(map);
                        summary.wordnet_origins[pos.index()] = Origin::External;
                        summary.sources.push(format!(
                            "wordnet.{}=external(path={},groups={groups},words={words})",
                            pos.label(),
                            path.display()
                        ));
                        loaded = true;
                    }
                    Ok(_) => {
                        warn!(
                            source = "wordnet",
                            pos = pos.label(),
                            origin = "external",
                            path = %path.display(),
                            reason = "no valid synonym groups after filtering",
                            "external WordNet file ignored; using embedded fallback"
                        );
                    }
                    Err(error) => {
                        warn!(
                            source = "wordnet",
                            pos = pos.label(),
                            origin = "external",
                            path = %path.display(),
                            error = %error,
                            "external WordNet file failed to load; using embedded fallback"
                        );
                    }
                }
            } else {
                warn!(
                    source = "wordnet",
                    pos = pos.label(),
                    origin = "external",
                    path = %path.display(),
                    reason = "external WordNet file is missing",
                    "using embedded WordNet fallback"
                );
            }
        }
        if !loaded {
            let result = embedded_wordnet.get_or_insert_with(embedded::wordnet);
            match result {
                Ok(wordnet) => {
                    lexicon.push_en_table(wordnet.table(pos).clone());
                    let counts = wordnet.pos_counts(pos);
                    summary.wordnet_origins[pos.index()] = Origin::Embedded;
                    summary.sources.push(format!(
                        "wordnet.{}=embedded(groups={},words={})",
                        pos.label(),
                        counts.groups,
                        counts.words
                    ));
                }
                Err(error) => {
                    warn!(
                        source = "wordnet",
                        pos = pos.label(),
                        origin = "embedded",
                        error = %error,
                        "embedded WordNet position unavailable"
                    );
                    summary
                        .embedded_errors
                        .push(format!("wordnet.{}: {error}", pos.label()));
                }
            }
        }
    }

    let lexicon = Arc::new(lexicon);
    summary.zh_words = lexicon.zh_word_count();
    summary.en_words = lexicon.en_word_count();
    LoadOutcome {
        lexicon,
        summary,
        elapsed: start.elapsed(),
    }
}

fn log_load(data_dir: &Path, lexicon: &Lexicon, summary: &LoadSummary, elapsed: Duration) {
    let elapsed_ms = elapsed.as_secs_f64() * 1000.0;
    let sources = if summary.sources.is_empty() {
        "none".to_owned()
    } else {
        summary.sources.join("; ")
    };
    if lexicon.is_empty() {
        warn!(
            path = %data_dir.display(),
            zh = 0usize,
            en = 0usize,
            sources = %sources,
            elapsed_ms,
            "no HowNet/WordNet synonyms available; keyword search uses exact tokens only"
        );
    } else {
        info!(
            path = %data_dir.display(),
            zh = summary.zh_words,
            en = summary.en_words,
            sources = %sources,
            elapsed_ms,
            "knowledge-base synonyms loaded"
        );
    }
}

/// External-only loader kept for unit tests and diagnostics: no embedded
/// fallback is consulted.
#[cfg(test)]
pub(crate) fn load_external(data_dir: &Path) -> Lexicon {
    let mut lexicon = Lexicon::empty();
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
                warn!(path = %path.display(), error = %error, "external HowNet cannot be parsed")
            }
        }
    }
    if let Some(dir) = find_wordnet_dir(data_dir) {
        for pos in WordNetPos::ALL {
            let path = dir.join(pos.file());
            if !path.is_file() {
                continue;
            }
            match load_wordnet_file(&path) {
                Ok(file) if !file.groups.is_empty() => {
                    let n = file.groups.len();
                    lexicon.push_en_map(table_from_groups(file.groups));
                    loaded.push(format!("{} ({n} synsets)", path.display()));
                }
                Ok(_) => {
                    warn!(path = %path.display(), pos = pos.label(), "external WordNet file has no valid synonym groups")
                }
                Err(error) => {
                    warn!(path = %path.display(), pos = pos.label(), error = %error, "external WordNet cannot be parsed")
                }
            }
        }
    }
    if lexicon.is_empty() {
        warn!(
            path = %data_dir.display(),
            "no external HowNet/WordNet found; keyword search uses exact tokens only"
        );
    } else {
        info!(
            zh = lexicon.zh_word_count(),
            en = lexicon.en_word_count(),
            sources = loaded.join("; "),
            "external knowledge-base synonyms loaded"
        );
    }
    lexicon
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
    .find(|dir| WORDNET_FILES.iter().any(|name| dir.join(name).is_file()))
}

fn read_text(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    decode_text(&bytes)
}

fn decode_text(bytes: &[u8]) -> Result<String, String> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(text.trim_start_matches('\u{feff}').to_owned());
    }
    let (decoded, _, had_errors) = encoding_rs::GB18030.decode(bytes);
    if had_errors && decoded.chars().filter(|ch| *ch == '\u{FFFD}').count() > 32 {
        return Err("neither UTF-8 nor readable GB18030".into());
    }
    Ok(decoded.into_owned())
}

fn load_hownet(path: &Path) -> Result<HownetGroups, String> {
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

fn groups_from_hownet(records: Vec<(String, String, String)>) -> HownetGroups {
    groups_from_hownet_with_stats(records).0
}

fn groups_from_hownet_with_stats(
    records: Vec<(String, String, String)>,
) -> (HownetGroups, HowNetStats) {
    let raw_records = records.len();
    let mut blank_def_records = 0usize;
    let mut zh_by_def: HashMap<String, HashSet<String>> = HashMap::new();
    let mut en_by_def: HashMap<String, HashSet<String>> = HashMap::new();
    let mut zh_invalid = 0usize;
    let mut en_invalid = 0usize;
    let mut zh_invalid_sample: Option<String> = None;
    let mut en_invalid_sample: Option<String> = None;
    for (zh, en, def) in records {
        if def.trim().is_empty() {
            blank_def_records += 1;
            continue;
        }
        if is_han_word(&zh) {
            zh_by_def.entry(def.clone()).or_default().insert(zh);
        } else {
            zh_invalid += 1;
            if zh_invalid_sample.is_none() && !zh.is_empty() {
                zh_invalid_sample = Some(sample_word(&zh));
            }
        }
        let en = en.to_ascii_lowercase();
        if is_en_word(&en) {
            en_by_def.entry(def).or_default().insert(en);
        } else {
            en_invalid += 1;
            if en_invalid_sample.is_none() && !en.is_empty() {
                en_invalid_sample = Some(sample_word(&en));
            }
        }
    }
    let (zh_groups, zh_stats) = compact_groups_with_stats(zh_by_def, zh_invalid, zh_invalid_sample);
    let (en_groups, en_stats) = compact_groups_with_stats(en_by_def, en_invalid, en_invalid_sample);
    (
        (zh_groups, en_groups),
        HowNetStats {
            raw_records,
            blank_def_records,
            zh: zh_stats,
            en: en_stats,
        },
    )
}

fn sample_word(word: &str) -> String {
    word.chars()
        .filter(|ch| !ch.is_control())
        .take(24)
        .collect()
}

fn compact_groups_with_stats(
    by_def: HashMap<String, HashSet<String>>,
    invalid_word_records: usize,
    invalid_word_sample: Option<String>,
) -> (Vec<Vec<String>>, HowNetLangStats) {
    let mut entries: Vec<(String, HashSet<String>)> = by_def.into_iter().collect();
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let distinct_defs = entries.len();
    let mut seen: HashSet<Vec<String>> = HashSet::new();
    let mut groups = Vec::new();
    let mut stats = HowNetLangStats {
        invalid_word_records,
        distinct_defs,
        invalid_word_sample,
        ..HowNetLangStats::default()
    };
    for (_, members) in entries {
        let mut words: Vec<String> = members.into_iter().collect();
        words.sort();
        if words.len() < 2 {
            stats.singleton_groups += 1;
            if stats.singleton_sample.is_empty() {
                stats.singleton_sample = words;
            }
            continue;
        }
        if words.len() > MAX_GROUP {
            stats.oversized_groups += 1;
            if stats.oversized_sample.is_empty() {
                stats.oversized_sample = words.iter().take(16).cloned().collect();
            }
            continue;
        }
        if seen.insert(words.clone()) {
            groups.push(words);
        } else {
            stats.duplicate_groups += 1;
        }
    }
    groups.sort();
    let mut unique: HashSet<&str> = HashSet::new();
    for group in &groups {
        for word in group {
            unique.insert(word.as_str());
        }
    }
    stats.valid_groups = groups.len();
    stats.valid_words = unique.len();
    (groups, stats)
}

fn add_owned_group_to_table(table: &mut SynonymMap, mut group: Vec<String>) {
    group.sort();
    group.dedup();
    if !(2..=MAX_GROUP).contains(&group.len()) {
        return;
    }
    let group: SynonymGroup = Arc::from(group);
    for word in group.iter() {
        let entry = table.entry(word.clone()).or_default();
        if !entry
            .iter()
            .any(|existing| existing.as_ref() == group.as_ref())
        {
            entry.push(group.clone());
        }
    }
}

fn table_from_groups(groups: Vec<Vec<String>>) -> SynonymMap {
    let mut table = SynonymMap::new();
    for group in groups {
        add_owned_group_to_table(&mut table, group);
    }
    table
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupStyle {
    Han,
    HowNetEn,
    WordNetEn,
}

fn wordnet_word_ok(word: &str) -> bool {
    !word.is_empty()
        && word.chars().count() >= 2
        && word == word.trim()
        && word == word.to_ascii_lowercase()
        && !word
            .chars()
            .any(|ch| ch.is_ascii_digit() || ch.is_control())
}

/// Shared group validation and normalization for embedded payloads.
fn normalize_group(mut words: Vec<String>, style: GroupStyle) -> Option<Vec<String>> {
    words.sort();
    words.dedup();
    if !(2..=MAX_GROUP).contains(&words.len()) {
        return None;
    }
    let valid = words.iter().all(|word| match style {
        GroupStyle::Han => is_han_word(word),
        GroupStyle::HowNetEn => is_en_word(word) && *word == word.to_ascii_lowercase(),
        GroupStyle::WordNetEn => wordnet_word_ok(word),
    });
    valid.then_some(words)
}

#[derive(Debug)]
struct LoadedWordNetFile {
    groups: Vec<Vec<String>>,
    #[allow(dead_code)]
    stats: WordNetFileStats,
}

fn load_wordnet_file(path: &Path) -> Result<LoadedWordNetFile, String> {
    let text = read_text(path)?;
    Ok(parse_wordnet_text(&text))
}

fn parse_wordnet_text(text: &str) -> LoadedWordNetFile {
    let mut stats = WordNetFileStats::default();
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut seen: HashSet<Vec<String>> = HashSet::new();
    for raw in text.lines() {
        stats.lines += 1;
        match parse_wordnet_record(raw) {
            WordNetRecord::NotRecord => stats.non_record_lines += 1,
            WordNetRecord::Malformed => {
                stats.synset_records += 1;
                stats.malformed_records += 1;
            }
            WordNetRecord::TooSmall(lemmas) => {
                stats.synset_records += 1;
                stats.short_groups += 1;
                if stats.short_sample.is_empty() {
                    stats.short_sample = lemmas.iter().take(16).cloned().collect();
                }
            }
            WordNetRecord::TooLarge(lemmas) => {
                stats.synset_records += 1;
                stats.oversized_groups += 1;
                if stats.oversized_sample.is_empty() {
                    stats.oversized_sample = lemmas.iter().take(16).cloned().collect();
                }
            }
            WordNetRecord::Group(mut lemmas) => {
                stats.synset_records += 1;
                lemmas.sort();
                let key = lemmas.clone();
                if seen.insert(key) {
                    groups.push(lemmas);
                } else {
                    stats.duplicate_groups += 1;
                }
            }
        }
    }
    groups.sort();
    let mut unique: HashSet<&str> = HashSet::new();
    for group in &groups {
        for word in group {
            unique.insert(word.as_str());
        }
    }
    stats.valid_groups = groups.len();
    stats.valid_words = unique.len();
    LoadedWordNetFile { groups, stats }
}

enum WordNetRecord {
    NotRecord,
    Malformed,
    TooSmall(Vec<String>),
    TooLarge(Vec<String>),
    Group(Vec<String>),
}

fn parse_wordnet_record(line: &str) -> WordNetRecord {
    let line = line.trim();
    if line.is_empty() || !line.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return WordNetRecord::NotRecord;
    }
    let left = line.split_once('|').map(|(left, _)| left).unwrap_or(line);
    let parts: Vec<&str> = left.split_whitespace().collect();
    if parts.len() < 5 {
        return WordNetRecord::Malformed;
    }
    let Ok(count) = u32::from_str_radix(parts[3], 16) else {
        return WordNetRecord::Malformed;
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
        return WordNetRecord::TooLarge(lemmas);
    }
    if lemmas.len() < 2 {
        return WordNetRecord::TooSmall(lemmas);
    }
    WordNetRecord::Group(lemmas)
}

#[cfg(test)]
fn parse_wordnet_line(line: &str) -> Vec<String> {
    match parse_wordnet_record(line) {
        WordNetRecord::Group(group) => group,
        _ => Vec::new(),
    }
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
    let protected = part_number_tokens(query);

    let flush_latin = |latin: &mut String, clauses: &mut Vec<String>| {
        if latin.is_empty() {
            return;
        }
        let word = latin.trim().to_lowercase();
        latin.clear();
        if word.is_empty() {
            return;
        }
        if let Some(clause) = latin_clause(&word, lexicon, &protected) {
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

fn part_number_tokens(query: &str) -> HashSet<String> {
    let mut protected = HashSet::new();
    let mut run = String::new();
    let flush = |run: &mut String, protected: &mut HashSet<String>| {
        if run.chars().any(|ch| ch.is_ascii_digit()) {
            for token in tokenize(run) {
                protected.insert(token);
            }
        }
        run.clear();
    };
    for ch in query.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            run.push(ch);
        } else {
            flush(&mut run, &mut protected);
        }
    }
    flush(&mut run, &mut protected);
    protected
}

fn latin_clause(word: &str, lexicon: &Lexicon, protected: &HashSet<String>) -> Option<String> {
    if protected.contains(word) || skip_token(word) {
        return quote_tokens(&[word.to_owned()]);
    }
    let Some(group) = lexicon.en_group(word) else {
        return quote_tokens(&[word.to_owned()]);
    };
    or_clauses(word, &group)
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
                if lexicon.zh_contains(&word) {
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
            if let Some(group) = lexicon.zh_group(&word) {
                if let Some(clause) = or_clauses(&word, &group) {
                    clauses.push(clause);
                }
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

fn or_clauses(origin: &str, group: &[&str]) -> Option<String> {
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

fn pick_synonyms(origin: &str, group: &[&str]) -> Vec<String> {
    let origin_len = origin.chars().count();
    let mut rest: Vec<&str> = group
        .iter()
        .copied()
        .filter(|word| *word != origin)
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
        out.push(word.to_owned());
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

/// Embedded license texts required for the bundled HowNet and WordNet data.
pub fn embedded_license_texts() -> [(&'static str, &'static str); 2] {
    [
        (
            "OpenHowNet core data (HowNet) - MIT License",
            embedded::HOWNET_LICENSE,
        ),
        (
            "Princeton WordNet 3.0 - WordNet 3.0 License",
            embedded::WORDNET_LICENSE,
        ),
    ]
}

/// Validate embedded resource integrity and exercise the production embedded
/// loaders and `match_query` path for every manifest sentinel. Does not read
/// external dictionaries, start services, use the network, or write files.
pub fn check_embedded() -> Result<serde_json::Value, String> {
    use serde_json::json;
    let started = Instant::now();
    let manifest = embedded::manifest()?;
    if manifest.format_version != manifest::FORMAT_VERSION {
        return Err(format!(
            "unsupported embedded synonyms manifest version {}",
            manifest.format_version
        ));
    }
    embedded::verify_integrity()?;
    let hownet = embedded::hownet().map_err(|error| format!("embedded HowNet: {error}"))?;
    let wordnet = embedded::wordnet().map_err(|error| format!("embedded WordNet: {error}"))?;

    let mut hownet_lexicon = Lexicon::empty();
    hownet_lexicon.push_zh_table(hownet.zh.clone(), hownet.zh_max);
    hownet_lexicon.push_en_table(hownet.en.clone());

    let default = embedded::default_lexicon();
    let mut hownet_queries = Vec::new();
    for (lang, pairs) in [
        ("zh", &manifest.hownet.sentinels.zh),
        ("en", &manifest.hownet.sentinels.en),
    ] {
        for pair in pairs {
            let source = sentinel_query(&hownet_lexicon, pair, "hownet")?;
            let combined = sentinel_query(&default.lexicon, pair, "default")?;
            hownet_queries.push(json!({
                "lang": lang,
                "query": pair.query,
                "synonym": pair.synonym,
                "source_expanded": source["expanded"],
                "combined_expanded": combined["expanded"],
                "match_query": source["match_query"],
            }));
        }
    }

    let mut pos_results = serde_json::Map::new();
    let pos_sentinel_lists = [
        (WordNetPos::Noun, &manifest.wordnet.sentinels.noun),
        (WordNetPos::Verb, &manifest.wordnet.sentinels.verb),
        (WordNetPos::Adj, &manifest.wordnet.sentinels.adj),
        (WordNetPos::Adv, &manifest.wordnet.sentinels.adv),
    ];
    for (pos, pairs) in pos_sentinel_lists {
        let mut pos_lexicon = Lexicon::empty();
        pos_lexicon.push_en_table(wordnet.table(pos).clone());
        let counts = wordnet.pos_counts(pos);
        let mut sentinels = Vec::new();
        for pair in pairs {
            let source = sentinel_query(&pos_lexicon, pair, pos.label())?;
            let combined = sentinel_query(&default.lexicon, pair, "default")?;
            sentinels.push(json!({
                "query": pair.query,
                "synonym": pair.synonym,
                "source_expanded": source["expanded"],
                "combined_expanded": combined["expanded"],
                "match_query": source["match_query"],
            }));
        }
        pos_results.insert(
            pos.label().to_owned(),
            json!({
                "groups": counts.groups,
                "words": counts.words,
                "sentinels": sentinels,
            }),
        );
    }

    Ok(json!({
        "ok": true,
        "format_version": manifest.format_version,
        "manifest": {
            "generator": manifest.generator.tool,
            "zstd": manifest.generator.zstd,
            "retrieved": manifest.generator.retrieved,
            "hownet_source": manifest.hownet.source.name,
            "hownet_version": manifest.hownet.source.version,
            "hownet_license": manifest.hownet.source.license,
            "wordnet_source": manifest.wordnet.source.name,
            "wordnet_version": manifest.wordnet.source.version,
            "wordnet_license": manifest.wordnet.source.license,
        },
        "sources": {
            "hownet": {
                "origin": "embedded",
                "asset": manifest.hownet.asset,
                "compressed_bytes": manifest.hownet.compressed_bytes,
                "uncompressed_bytes": manifest.hownet.uncompressed_bytes,
                "compressed_sha256": manifest.hownet.compressed_sha256,
                "uncompressed_sha256": manifest.hownet.uncompressed_sha256,
                "zh_groups": hownet.counts.zh_groups,
                "zh_words": hownet.counts.zh_words,
                "en_groups": hownet.counts.en_groups,
                "en_words": hownet.counts.en_words,
                "sentinels": hownet_queries,
            },
            "wordnet": {
                "origin": "embedded",
                "asset": manifest.wordnet.asset,
                "compressed_bytes": manifest.wordnet.compressed_bytes,
                "uncompressed_bytes": manifest.wordnet.uncompressed_bytes,
                "compressed_sha256": manifest.wordnet.compressed_sha256,
                "uncompressed_sha256": manifest.wordnet.uncompressed_sha256,
                "groups": manifest.wordnet.baseline.groups,
                "unique_words": manifest.wordnet.baseline.unique_words,
                "pos": pos_results,
            },
        },
        "elapsed_ms": started.elapsed().as_secs_f64() * 1000.0,
    }))
}

fn sentinel_query(
    lexicon: &Lexicon,
    pair: &SentinelPair,
    source: &str,
) -> Result<serde_json::Value, String> {
    let expression = match_query(&pair.query, lexicon).ok_or_else(|| {
        format!(
            "{source} sentinel query {:?} produced no match expression",
            pair.query
        )
    })?;
    let expected = quote_tokens(&tokenize(&pair.synonym)).unwrap_or_default();
    let expanded = !expected.is_empty() && expression.contains(&expected);
    if !expanded {
        return Err(format!(
            "{source} sentinel query {:?} did not expand to {:?}: {expression}",
            pair.query, pair.synonym
        ));
    }
    Ok(serde_json::json!({
        "expanded": expanded,
        "match_query": expression,
    }))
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
        let lexicon = load_external(&dir);
        let zh = match_query("修理", &lexicon).unwrap();
        assert!(zh.contains("\"维修\""), "{zh}");
        let en = match_query("repair", &lexicon).unwrap();
        assert!(en.contains("\"fix\""), "{en}");
        assert!(en.contains("\"mending\""), "{en}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_hownet_keeps_json_bom_and_gb18030_support() {
        let classic = "NO.=1\nW_C=维修\nW_E=repair\nDEF={repair|修理}\n\n\
                       NO.=2\nW_C=保养\nW_E=mend\nDEF={repair|修理}\n";

        let dir = temp_dir();
        fs::write(
            dir.join("hownet.json"),
            r#"[{"W_C":"维修","W_E":"repair","DEF":"{repair|修理}"},{"W_C":"保养","W_E":"mend","DEF":"{repair|修理}"}]"#,
        )
        .unwrap();
        let outcome = load_detailed(&dir);
        assert_eq!(outcome.summary.hownet_origin, Origin::External);
        assert!(match_query("维修", &outcome.lexicon)
            .unwrap()
            .contains("\"保养\""));
        let _ = fs::remove_dir_all(&dir);

        let dir = temp_dir();
        let (encoded, _, had_errors) = encoding_rs::GB18030.encode(classic);
        assert!(!had_errors);
        fs::write(dir.join("hownet.txt"), encoded.as_ref()).unwrap();
        let outcome = load_detailed(&dir);
        assert_eq!(outcome.summary.hownet_origin, Origin::External);
        assert!(match_query("维修", &outcome.lexicon)
            .unwrap()
            .contains("\"保养\""));
        let _ = fs::remove_dir_all(&dir);

        let dir = temp_dir();
        let mut bom = vec![0xef, 0xbb, 0xbf];
        bom.extend_from_slice(classic.as_bytes());
        fs::write(dir.join("HowNet.txt"), bom).unwrap();
        let outcome = load_detailed(&dir);
        assert_eq!(outcome.summary.hownet_origin, Origin::External);
        assert!(match_query("维修", &outcome.lexicon)
            .unwrap()
            .contains("\"保养\""));
        let _ = fs::remove_dir_all(&dir);
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xgrass-kb-syn-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        use std::fmt::Write as _;
        let digest = Sha256::digest(bytes);
        let mut out = String::with_capacity(digest.len() * 2);
        for byte in digest {
            let _ = write!(out, "{byte:02x}");
        }
        out
    }

    fn sentinel_expanded(lexicon: &Lexicon, pair: &SentinelPair) -> bool {
        let Some(expression) = match_query(&pair.query, lexicon) else {
            return false;
        };
        let expected = quote_tokens(&tokenize(&pair.synonym)).unwrap_or_default();
        !expected.is_empty() && expression.contains(&expected)
    }

    fn assert_direct_logic_separated(pair: &SentinelPair) {
        let query_tokens: HashSet<String> = tokenize(&pair.query).into_iter().collect();
        for token in tokenize(&pair.synonym) {
            assert!(
                !query_tokens.contains(&token),
                "sentinel {:?} -> {:?} shares a direct FTS token {token:?}",
                pair.query,
                pair.synonym
            );
        }
    }

    fn write_all_external_wordnet(dir: &Path) {
        write_wordnet_file(dir, "data.noun", "n", "zqnoun", "zqthing");
        write_wordnet_file(dir, "data.verb", "v", "zqverb", "zqact");
        write_wordnet_file(dir, "data.adj", "a", "zqadj", "zqfine");
        write_wordnet_file(dir, "data.adv", "r", "zqadv", "zqfast");
    }

    fn write_wordnet_file(dir: &Path, file: &str, kind: &str, first: &str, second: &str) {
        let wordnet = dir.join("wordnet");
        fs::create_dir_all(&wordnet).unwrap();
        fs::write(
            wordnet.join(file),
            format!("00001740 03 {kind} 02 {first} 0 {second} 0 000 | test\n"),
        )
        .unwrap();
    }

    fn unique_hownet_fixture() -> String {
        format!(
            "{HOWNET_FIXTURE}\nNO.=6\nW_C=甲乙\nW_E=zqxword\nDEF={{zz|测试}}\n\n\
             NO.=7\nW_C=丙丁\nW_E=zqxterm\nDEF={{zz|测试}}\n"
        )
    }

    fn unique_hownet_dir() -> PathBuf {
        let dir = temp_dir();
        fs::write(dir.join("hownet.txt"), unique_hownet_fixture()).unwrap();
        dir
    }

    #[test]
    fn embedded_manifest_matches_reviewed_baseline_and_integrity() {
        let manifest = embedded::manifest().unwrap();
        assert_eq!(manifest.format_version, 1);
        let hownet = &manifest.baseline.hownet;
        assert!(hownet.zh_groups >= 12_000, "{hownet:?}");
        assert!(hownet.zh_words >= 40_000, "{hownet:?}");
        assert!(hownet.en_groups >= 6_500, "{hownet:?}");
        assert!(hownet.en_words >= 20_000, "{hownet:?}");
        let wordnet = &manifest.baseline.wordnet;
        assert!(wordnet.noun.groups >= 39_000, "{wordnet:?}");
        assert!(wordnet.noun.words >= 88_000, "{wordnet:?}");
        assert!(wordnet.verb.groups >= 5_000, "{wordnet:?}");
        assert!(wordnet.adj.groups >= 6_000, "{wordnet:?}");
        assert!(wordnet.adv.groups >= 1_000, "{wordnet:?}");
        assert!(wordnet.groups >= 52_000, "{wordnet:?}");
        assert!(wordnet.unique_words >= 100_000, "{wordnet:?}");

        let hownet_stats = &manifest.hownet.stats;
        assert!(hownet_stats.raw_records >= 200_000);
        assert_eq!(hownet_stats.zh.valid_groups, hownet.zh_groups);
        assert_eq!(hownet_stats.zh.valid_words, hownet.zh_words);
        assert_eq!(hownet_stats.en.valid_groups, hownet.en_groups);
        assert_eq!(hownet_stats.en.valid_words, hownet.en_words);
        for (label, lang) in [("zh", &hownet_stats.zh), ("en", &hownet_stats.en)] {
            assert_eq!(
                lang.distinct_defs,
                lang.singleton_groups
                    + lang.oversized_groups
                    + lang.duplicate_groups
                    + lang.valid_groups,
                "HowNet {label} filtering reasons"
            );
            assert!(lang.oversized_groups > 0, "HowNet {label}");
            assert!(lang.singleton_groups > 0, "HowNet {label}");
        }

        let file_stats = [
            ("noun", &manifest.wordnet.stats.files.noun, &wordnet.noun),
            ("verb", &manifest.wordnet.stats.files.verb, &wordnet.verb),
            ("adj", &manifest.wordnet.stats.files.adj, &wordnet.adj),
            ("adv", &manifest.wordnet.stats.files.adv, &wordnet.adv),
        ];
        for (label, file, baseline) in file_stats {
            let stats = &file.stats;
            assert_eq!(stats.valid_groups, baseline.groups, "WordNet {label}");
            assert_eq!(stats.valid_words, baseline.words, "WordNet {label}");
            assert_eq!(
                stats.synset_records,
                stats.malformed_records
                    + stats.short_groups
                    + stats.oversized_groups
                    + stats.duplicate_groups
                    + stats.valid_groups,
                "WordNet {label} filtering reasons"
            );
            assert_eq!(stats.lines, stats.synset_records + stats.non_record_lines);
        }
        assert_eq!(
            wordnet.groups,
            wordnet.noun.groups + wordnet.verb.groups + wordnet.adj.groups + wordnet.adv.groups
        );

        embedded::verify_integrity().unwrap();
        let report = check_embedded().unwrap();
        assert_eq!(report["ok"], true);
        assert_eq!(report["sources"]["hownet"]["origin"], "embedded");
        assert_eq!(report["sources"]["wordnet"]["origin"], "embedded");
        assert!(
            report["sources"]["hownet"]["sentinels"]
                .as_array()
                .unwrap()
                .len()
                >= 4
        );
        for pos in ["noun", "verb", "adj", "adv"] {
            assert_eq!(
                report["sources"]["wordnet"]["pos"][pos]["groups"],
                serde_json::json!(match pos {
                    "noun" => wordnet.noun.groups,
                    "verb" => wordnet.verb.groups,
                    "adj" => wordnet.adj.groups,
                    _ => wordnet.adv.groups,
                })
            );
            assert!(report["sources"]["wordnet"]["pos"][pos]["sentinels"]
                .as_array()
                .unwrap()
                .iter()
                .all(|sentinel| sentinel["source_expanded"] == true
                    && sentinel["combined_expanded"] == true));
        }

        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/synonyms");
        for (file, expected) in [
            (
                "licenses/OpenHowNet-MIT.txt",
                manifest.hownet.source.license_sha256.as_str(),
            ),
            (
                "licenses/WordNet-3.0-LICENSE.txt",
                manifest.wordnet.source.license_sha256.as_str(),
            ),
        ] {
            let bytes = fs::read(assets.join(file)).unwrap();
            assert_eq!(sha256_hex(&bytes), expected, "{file}");
        }
        assert_eq!(
            sha256_hex(&fs::read(assets.join(&manifest.hownet.asset)).unwrap()),
            manifest.hownet.compressed_sha256
        );
        assert_eq!(
            sha256_hex(&fs::read(assets.join(&manifest.wordnet.asset)).unwrap()),
            manifest.wordnet.compressed_sha256
        );
        assert!(!assets.join("hownet.txt").exists());
        assert!(!assets.join("data.noun").exists());
    }

    #[test]
    fn embedded_queries_cover_every_sentinel_per_source() {
        let manifest = embedded::manifest().unwrap();
        let hownet = embedded::hownet().unwrap();
        let mut hownet_lexicon = Lexicon::empty();
        hownet_lexicon.push_zh_table(hownet.zh.clone(), hownet.zh_max);
        hownet_lexicon.push_en_table(hownet.en.clone());

        let wordnet = embedded::wordnet().unwrap();
        let mut per_pos = Vec::new();
        let mut wordnet_all = Lexicon::empty();
        for pos in WordNetPos::ALL {
            let mut lexicon = Lexicon::empty();
            lexicon.push_en_table(wordnet.table(pos).clone());
            per_pos.push(lexicon);
            wordnet_all.push_en_table(wordnet.table(pos).clone());
        }

        for pairs in [&manifest.hownet.sentinels.zh, &manifest.hownet.sentinels.en] {
            assert!(!pairs.is_empty());
            for pair in pairs {
                assert_direct_logic_separated(pair);
                assert!(
                    sentinel_expanded(&hownet_lexicon, pair),
                    "HowNet sentinel {:?} -> {:?}",
                    pair.query,
                    pair.synonym
                );
            }
        }
        assert!(!manifest.hownet.sentinels.en.is_empty());
        for pair in &manifest.hownet.sentinels.en {
            assert!(
                !sentinel_expanded(&wordnet_all, pair),
                "HowNet sentinel {:?} -> {:?} must not be covered by WordNet",
                pair.query,
                pair.synonym
            );
        }

        let lists = [
            (WordNetPos::Noun, &manifest.wordnet.sentinels.noun),
            (WordNetPos::Verb, &manifest.wordnet.sentinels.verb),
            (WordNetPos::Adj, &manifest.wordnet.sentinels.adj),
            (WordNetPos::Adv, &manifest.wordnet.sentinels.adv),
        ];
        for (pos, pairs) in lists {
            assert!(!pairs.is_empty(), "WordNet {}", pos.label());
            for pair in pairs {
                assert_direct_logic_separated(pair);
                assert!(
                    sentinel_expanded(&per_pos[pos.index()], pair),
                    "WordNet {} sentinel {:?} -> {:?}",
                    pos.label(),
                    pair.query,
                    pair.synonym
                );
                assert!(
                    !sentinel_expanded(&hownet_lexicon, pair),
                    "WordNet {} sentinel {:?} -> {:?} must not be covered by HowNet",
                    pos.label(),
                    pair.query,
                    pair.synonym
                );
            }
        }
    }

    #[test]
    fn empty_directory_uses_shared_cached_embedded_lexicon() {
        let dir = temp_dir();
        let first = load_detailed(&dir);
        let second = load_detailed(&dir);
        assert_eq!(first.summary.hownet_origin, Origin::Embedded);
        assert_eq!(first.summary.wordnet_origins, [Origin::Embedded; 4]);
        assert!(Arc::ptr_eq(&first.lexicon, &second.lexicon));
        assert!(first.summary.embedded_errors.is_empty());
        assert!(first
            .summary
            .sources
            .iter()
            .any(|line| line.starts_with("hownet=embedded")));
        assert!(match_query("故障", &first.lexicon)
            .unwrap()
            .contains("\"毛病\""));
        assert!(match_query("happy", &first.lexicon)
            .unwrap()
            .contains("\"glad\""));
        assert!(match_query("automobile", &first.lexicon)
            .unwrap()
            .contains("\"motorcar\""));
        assert!(match_query("error", &first.lexicon)
            .unwrap()
            .contains("\"blunder\""));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_loads_share_the_embedded_cache() {
        let dir = temp_dir();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let dir = dir.clone();
                std::thread::spawn(move || load_detailed(&dir))
            })
            .collect();
        let outcomes: Vec<LoadOutcome> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        for outcome in &outcomes {
            assert_eq!(outcome.summary.hownet_origin, Origin::Embedded);
            assert_eq!(outcome.summary.wordnet_origins, [Origin::Embedded; 4]);
            assert!(Arc::ptr_eq(&outcomes[0].lexicon, &outcome.lexicon));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_hownet_replaces_embedded_hownet_only() {
        let dir = unique_hownet_dir();
        let outcome = load_detailed(&dir);
        assert_eq!(outcome.summary.hownet_origin, Origin::External);
        assert_eq!(outcome.summary.wordnet_origins, [Origin::Embedded; 4]);
        assert!(match_query("修理", &outcome.lexicon)
            .unwrap()
            .contains("\"维修\""));
        assert!(match_query("甲乙", &outcome.lexicon)
            .unwrap()
            .contains("\"丙丁\""));
        assert!(match_query("zqxword", &outcome.lexicon)
            .unwrap()
            .contains("\"zqxterm\""));
        assert!(!match_query("故障", &outcome.lexicon)
            .unwrap()
            .contains("\"毛病\""));
        assert!(!match_query("error", &outcome.lexicon)
            .unwrap()
            .contains("\"blunder\""));
        assert!(match_query("happy", &outcome.lexicon)
            .unwrap()
            .contains("\"glad\""));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_wordnet_replaces_matching_pos_and_fills_missing_pos() {
        let dir = temp_dir();
        write_wordnet_file(&dir, "data.noun", "n", "zqnoun", "zqthing");
        let outcome = load_detailed(&dir);
        assert_eq!(outcome.summary.hownet_origin, Origin::Embedded);
        assert_eq!(
            outcome.summary.wordnet_origins,
            [
                Origin::External,
                Origin::Embedded,
                Origin::Embedded,
                Origin::Embedded
            ]
        );
        assert!(match_query("zqnoun", &outcome.lexicon)
            .unwrap()
            .contains("\"zqthing\""));
        assert!(!match_query("automobile", &outcome.lexicon)
            .unwrap()
            .contains("\"motorcar\""));
        assert!(match_query("happy", &outcome.lexicon)
            .unwrap()
            .contains("\"glad\""));
        assert!(match_query("inhale", &outcome.lexicon)
            .unwrap()
            .contains("\"inspire\""));
        assert!(match_query("quickly", &outcome.lexicon)
            .unwrap()
            .contains("\"speedily\""));
        assert!(match_query("故障", &outcome.lexicon)
            .unwrap()
            .contains("\"毛病\""));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_external_sources_replace_embedded_lexicon() {
        let dir = unique_hownet_dir();
        write_all_external_wordnet(&dir);
        let outcome = load_detailed(&dir);
        assert_eq!(outcome.summary.hownet_origin, Origin::External);
        assert_eq!(outcome.summary.wordnet_origins, [Origin::External; 4]);
        assert!(match_query("修理", &outcome.lexicon)
            .unwrap()
            .contains("\"维修\""));
        assert!(match_query("甲乙", &outcome.lexicon)
            .unwrap()
            .contains("\"丙丁\""));
        assert!(match_query("zqxword", &outcome.lexicon)
            .unwrap()
            .contains("\"zqxterm\""));
        for (query, synonym) in [
            ("zqnoun", "zqthing"),
            ("zqverb", "zqact"),
            ("zqadj", "zqfine"),
            ("zqadv", "zqfast"),
        ] {
            assert!(
                match_query(query, &outcome.lexicon)
                    .unwrap()
                    .contains(&format!("\"{synonym}\"")),
                "external WordNet {query} -> {synonym}"
            );
        }
        assert!(!match_query("故障", &outcome.lexicon)
            .unwrap()
            .contains("\"毛病\""));
        assert!(!match_query("error", &outcome.lexicon)
            .unwrap()
            .contains("\"blunder\""));
        for (query, synonym) in [
            ("automobile", "motorcar"),
            ("inhale", "inspire"),
            ("happy", "glad"),
            ("quickly", "speedily"),
        ] {
            assert!(
                !match_query(query, &outcome.lexicon)
                    .unwrap()
                    .contains(&format!("\"{synonym}\"")),
                "external WordNet should replace embedded entry for {query}"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn damaged_empty_and_partial_external_sources_fall_back_per_source() {
        let dir = temp_dir();
        write_wordnet_file(&dir, "data.noun", "n", "zqnoun", "zqthing");
        // Unreadable bytes (not UTF-8 and too many GB18030 replacement chars).
        fs::write(dir.join("hownet.txt"), vec![0xffu8; 128]).unwrap();
        fs::write(dir.join("wordnet/data.verb"), vec![0xffu8; 128]).unwrap();
        fs::write(dir.join("wordnet/data.adj"), "").unwrap();
        // data.adv is missing on purpose.
        let outcome = load_detailed(&dir);
        assert_eq!(outcome.summary.hownet_origin, Origin::Embedded);
        assert_eq!(
            outcome.summary.wordnet_origins,
            [
                Origin::External,
                Origin::Embedded,
                Origin::Embedded,
                Origin::Embedded
            ]
        );
        assert!(match_query("故障", &outcome.lexicon)
            .unwrap()
            .contains("\"毛病\""));
        assert!(match_query("error", &outcome.lexicon)
            .unwrap()
            .contains("\"blunder\""));
        assert!(match_query("zqnoun", &outcome.lexicon)
            .unwrap()
            .contains("\"zqthing\""));
        assert!(match_query("happy", &outcome.lexicon)
            .unwrap()
            .contains("\"glad\""));
        assert!(match_query("inhale", &outcome.lexicon)
            .unwrap()
            .contains("\"inspire\""));
        assert!(match_query("quickly", &outcome.lexicon)
            .unwrap()
            .contains("\"speedily\""));
        let _ = fs::remove_dir_all(&dir);

        // External files that parse but contain only filtered-away groups.
        let dir = temp_dir();
        fs::write(
            dir.join("hownet.txt"),
            "NO.=1\nW_C=维修\nW_E=repair\nDEF={x|单}\n\n\
             NO.=2\nW_C=保养\nW_E=mend\nDEF={y|单}\n",
        )
        .unwrap();
        write_wordnet_file(&dir, "data.noun", "n", "zqnoun", "zqthing");
        fs::write(
            dir.join("wordnet/data.noun"),
            "00001740 03 n 01 solo 0 000 | single lemma\n",
        )
        .unwrap();
        let outcome = load_detailed(&dir);
        assert_eq!(outcome.summary.hownet_origin, Origin::Embedded);
        assert_eq!(outcome.summary.wordnet_origins[0], Origin::Embedded);
        assert!(match_query("故障", &outcome.lexicon)
            .unwrap()
            .contains("\"毛病\""));
        assert!(match_query("automobile", &outcome.lexicon)
            .unwrap()
            .contains("\"motorcar\""));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn different_user_directories_do_not_pollute_each_other() {
        let dir_a = unique_hownet_dir();
        let dir_b = temp_dir();
        let dir_c = temp_dir();
        fs::write(
            dir_c.join("hownet.txt"),
            "NO.=1\nW_C=戊己\nW_E=alpha\nDEF={x|共同}\n\n\
             NO.=2\nW_C=庚辛\nW_E=beta\nDEF={x|共同}\n",
        )
        .unwrap();

        let a = load_detailed(&dir_a);
        let b = load_detailed(&dir_b);
        let c = load_detailed(&dir_c);
        let a_again = load_detailed(&dir_a);
        assert!(!Arc::ptr_eq(&a.lexicon, &b.lexicon));
        assert!(!Arc::ptr_eq(&a.lexicon, &c.lexicon));
        assert_eq!(a.summary.hownet_origin, Origin::External);
        assert_eq!(c.summary.hownet_origin, Origin::External);
        assert_eq!(a_again.summary.hownet_origin, Origin::External);
        assert!(match_query("修理", &a.lexicon)
            .unwrap()
            .contains("\"维修\""));
        assert!(match_query("甲乙", &a.lexicon)
            .unwrap()
            .contains("\"丙丁\""));
        assert!(!match_query("戊己", &a.lexicon)
            .unwrap()
            .contains("\"庚辛\""));
        assert!(match_query("故障", &b.lexicon)
            .unwrap()
            .contains("\"毛病\""));
        assert!(!match_query("甲乙", &b.lexicon)
            .unwrap()
            .contains("\"丙丁\""));
        assert!(match_query("戊己", &c.lexicon)
            .unwrap()
            .contains("\"庚辛\""));
        assert!(!match_query("甲乙", &c.lexicon)
            .unwrap()
            .contains("\"丙丁\""));
        assert!(match_query("修理", &a_again.lexicon)
            .unwrap()
            .contains("\"维修\""));
        assert!(match_query("甲乙", &a_again.lexicon)
            .unwrap()
            .contains("\"丙丁\""));
        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
        let _ = fs::remove_dir_all(&dir_c);
    }

    #[test]
    fn hownet_group_filters_and_are_bitwise_noise() {
        let mut records = String::new();
        for index in 0..13 {
            records.push_str(&format!(
                "NO.={index}\nW_C=甲{index_char}\nW_E=word{letter}\nDEF={{oversized|超}}\n\n",
                index_char = char::from_u32('甲' as u32 + index + 1).unwrap(),
                letter = char::from(b'a' + index as u8),
            ));
        }
        records.push_str("NO.=90\nW_C=孤单\nW_E=solo\nDEF={solo|单}\n");
        records.push_str("NO.=91\nW_C=维修\nW_E=fix\nDEF={pair|对}\n");
        records.push_str("NO.=92\nW_C=保养\nW_E=mend\nDEF={pair|对}\n");
        records.push_str("NO.=93\nW_C=1号\nW_E=123\nDEF={bad|坏}\n");
        let ((zh, en), stats) = groups_from_hownet_with_stats(parse_hownet_classic(&records));
        assert_eq!(zh, vec![vec!["保养".to_owned(), "维修".to_owned()]]);
        assert_eq!(en, vec![vec!["fix".to_owned(), "mend".to_owned()]]);
        assert_eq!(stats.zh.oversized_groups, 1);
        assert_eq!(stats.zh.singleton_groups, 1);
        assert_eq!(stats.zh.invalid_word_records, 1);
        assert_eq!(stats.en.oversized_groups, 1);
        assert_eq!(stats.en.invalid_word_records, 1);
        assert_eq!(stats.zh.valid_groups, 1);
        assert_eq!(stats.zh.valid_words, 2);
        assert_eq!(stats.en.valid_groups, 1);
        assert_eq!(stats.en.valid_words, 2);
    }

    #[test]
    fn max_or_is_enforced_for_large_valid_groups() {
        let words = [
            "维修", "保养", "维护", "检修", "修复", "养护", "护养", "修理", "保全", "看护", "照管",
            "管护",
        ];
        let mut fixture = String::new();
        for (index, word) in words.iter().enumerate() {
            fixture.push_str(&format!(
                "NO.={index}\nW_C={word}\nW_E=word{index}\nDEF={{repair|修理}}\n\n"
            ));
        }
        let mut lexicon = Lexicon::empty();
        let (zh, en) = groups_from_hownet(parse_hownet_classic(&fixture));
        assert_eq!(zh.len(), 1);
        assert_eq!(zh[0].len(), 12);
        lexicon.add_groups(zh, true);
        lexicon.add_groups(en, false);
        let expression = match_query("维修", &lexicon).unwrap();
        assert!(expression.contains("\"保养\""), "{expression}");
        let alternatives = expression.matches(" OR ").count();
        assert!(alternatives < MAX_OR, "{expression}");
        assert!(
            expression.matches('"').count() <= MAX_OR * 2,
            "{expression}"
        );
    }
}
