//! Compile-time embedded HowNet and WordNet synonym resources.

use std::collections::HashSet;
use std::io::Read;
use std::sync::{Arc, OnceLock};

use sha2::{Digest, Sha256};

use super::manifest::{
    HowNetCounts, PosCounts, SynonymManifest, WordNetCounts, FORMAT_VERSION, PAYLOAD_HEADER,
};
use super::{normalize_group, GroupStyle, Lexicon, SynonymMap, WordNetPos, MAX_EMBEDDED_BYTES};

fn build_table_from_groups(groups: Vec<Vec<String>>) -> SynonymMap {
    super::table_from_groups(groups)
}

const HOWNET_ZST: &[u8] = include_bytes!("../../../assets/synonyms/hownet.zst");
const WORDNET_ZST: &[u8] = include_bytes!("../../../assets/synonyms/wordnet.zst");
const MANIFEST_JSON: &str = include_str!("../../../assets/synonyms/manifest.json");

pub const HOWNET_LICENSE: &str =
    include_str!("../../../assets/synonyms/licenses/OpenHowNet-MIT.txt");
pub const WORDNET_LICENSE: &str =
    include_str!("../../../assets/synonyms/licenses/WordNet-3.0-LICENSE.txt");

static MANIFEST: OnceLock<Result<SynonymManifest, String>> = OnceLock::new();
static HOWNET: OnceLock<Result<Arc<HowNetEmbedded>, String>> = OnceLock::new();
static WORDNET: OnceLock<Result<Arc<WordNetEmbedded>, String>> = OnceLock::new();
static DEFAULT: OnceLock<EmbeddedDefault> = OnceLock::new();

pub(super) struct HowNetEmbedded {
    pub(super) zh: Arc<SynonymMap>,
    pub(super) en: Arc<SynonymMap>,
    pub(super) zh_max: usize,
    pub(super) counts: HowNetCounts,
}

pub(super) struct WordNetEmbedded {
    tables: [Arc<SynonymMap>; 4],
    counts: [PosCounts; 4],
    #[allow(dead_code)]
    totals: WordNetCounts,
}

impl WordNetEmbedded {
    pub(super) fn table(&self, pos: WordNetPos) -> &Arc<SynonymMap> {
        &self.tables[pos.index()]
    }

    pub(super) fn pos_counts(&self, pos: WordNetPos) -> PosCounts {
        self.counts[pos.index()].clone()
    }
}

pub(super) struct EmbeddedDefault {
    pub(super) lexicon: Arc<Lexicon>,
    pub(super) hownet: Result<Arc<HowNetEmbedded>, String>,
    pub(super) wordnet: Result<Arc<WordNetEmbedded>, String>,
    pub(super) zh_words: usize,
    pub(super) en_words: usize,
}

pub(super) fn manifest() -> Result<&'static SynonymManifest, String> {
    MANIFEST
        .get_or_init(|| {
            serde_json::from_str(MANIFEST_JSON)
                .map_err(|error| format!("embedded synonym manifest is invalid: {error}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub(super) fn hownet() -> Result<Arc<HowNetEmbedded>, String> {
    HOWNET
        .get_or_init(|| {
            let manifest = manifest()?;
            if manifest.format_version != FORMAT_VERSION {
                return Err(format!(
                    "unsupported manifest version {}",
                    manifest.format_version
                ));
            }
            load_hownet_from_bytes(HOWNET_ZST, manifest).map(Arc::new)
        })
        .clone()
}

pub(super) fn wordnet() -> Result<Arc<WordNetEmbedded>, String> {
    WORDNET
        .get_or_init(|| {
            let manifest = manifest()?;
            if manifest.format_version != FORMAT_VERSION {
                return Err(format!(
                    "unsupported manifest version {}",
                    manifest.format_version
                ));
            }
            load_wordnet_from_bytes(WORDNET_ZST, manifest).map(Arc::new)
        })
        .clone()
}

pub(super) fn default_lexicon() -> &'static EmbeddedDefault {
    DEFAULT.get_or_init(|| {
        let hownet = hownet();
        let wordnet = wordnet();
        let mut lexicon = Lexicon::empty();
        if let Ok(hownet) = &hownet {
            lexicon.push_zh_table(hownet.zh.clone(), hownet.zh_max);
            lexicon.push_en_table(hownet.en.clone());
        }
        if let Ok(wordnet) = &wordnet {
            for pos in WordNetPos::ALL {
                lexicon.push_en_table(wordnet.table(pos).clone());
            }
        }
        let zh_words = lexicon.zh_word_count();
        let en_words = lexicon.en_word_count();
        EmbeddedDefault {
            lexicon: Arc::new(lexicon),
            hownet,
            wordnet,
            zh_words,
            en_words,
        }
    })
}

fn load_hownet_from_bytes(
    compressed: &[u8],
    manifest: &SynonymManifest,
) -> Result<HowNetEmbedded, String> {
    let expected = &manifest.hownet;
    if expected.format_version != FORMAT_VERSION {
        return Err(format!(
            "hownet manifest format version {} is unsupported",
            expected.format_version
        ));
    }
    if compressed.len() != expected.compressed_bytes {
        return Err(format!(
            "hownet.zst is {} bytes; manifest expects {}",
            compressed.len(),
            expected.compressed_bytes
        ));
    }
    let text = decompress_payload(compressed, MAX_EMBEDDED_BYTES)?;
    if text.len() != expected.uncompressed_bytes {
        return Err(format!(
            "hownet payload is {} bytes; manifest expects {}",
            text.len(),
            expected.uncompressed_bytes
        ));
    }
    let parsed = parse_embedded_payload(
        &text,
        &[("zh", GroupStyle::Han), ("en", GroupStyle::HowNetEn)],
    )?;
    let mut zh_groups = None;
    let mut en_groups = None;
    for (section, groups) in parsed {
        match section {
            "zh" => zh_groups = Some(groups),
            "en" => en_groups = Some(groups),
            other => return Err(format!("unexpected hownet section {other}")),
        }
    }
    let zh_groups = zh_groups.ok_or_else(|| "hownet payload is missing zh".to_owned())?;
    let en_groups = en_groups.ok_or_else(|| "hownet payload is missing en".to_owned())?;
    let zh_group_count = zh_groups.len();
    let en_group_count = en_groups.len();
    let zh = Arc::new(build_table_from_groups(zh_groups));
    let en = Arc::new(build_table_from_groups(en_groups));
    let counts = HowNetCounts {
        zh_groups: zh_group_count,
        zh_words: zh.len(),
        en_groups: en_group_count,
        en_words: en.len(),
    };
    if counts != manifest.baseline.hownet {
        return Err(format!(
            "hownet counts do not match manifest baseline: actual={counts:?} baseline={:?}",
            manifest.baseline.hownet
        ));
    }
    Ok(HowNetEmbedded {
        zh_max: super::zh_max_of(&zh),
        zh,
        en,
        counts,
    })
}

fn load_wordnet_from_bytes(
    compressed: &[u8],
    manifest: &SynonymManifest,
) -> Result<WordNetEmbedded, String> {
    let expected = &manifest.wordnet;
    if expected.format_version != FORMAT_VERSION {
        return Err(format!(
            "wordnet manifest format version {} is unsupported",
            expected.format_version
        ));
    }
    if compressed.len() != expected.compressed_bytes {
        return Err(format!(
            "wordnet.zst is {} bytes; manifest expects {}",
            compressed.len(),
            expected.compressed_bytes
        ));
    }
    let text = decompress_payload(compressed, MAX_EMBEDDED_BYTES)?;
    if text.len() != expected.uncompressed_bytes {
        return Err(format!(
            "wordnet payload is {} bytes; manifest expects {}",
            text.len(),
            expected.uncompressed_bytes
        ));
    }
    let parsed = parse_embedded_payload(
        &text,
        &[
            ("noun", GroupStyle::WordNetEn),
            ("verb", GroupStyle::WordNetEn),
            ("adj", GroupStyle::WordNetEn),
            ("adv", GroupStyle::WordNetEn),
        ],
    )?;
    let mut groups_by_pos: [Vec<Vec<String>>; 4] = Default::default();
    for (section, groups) in parsed {
        let pos = WordNetPos::ALL
            .iter()
            .copied()
            .find(|pos| pos.label() == section)
            .ok_or_else(|| format!("unexpected wordnet section {section}"))?;
        groups_by_pos[pos.index()] = groups;
    }
    let mut tables: Vec<Arc<SynonymMap>> = Vec::with_capacity(4);
    let mut counts: Vec<PosCounts> = Vec::with_capacity(4);
    let mut unique_words: HashSet<String> = HashSet::new();
    for pos in WordNetPos::ALL {
        let groups = std::mem::take(&mut groups_by_pos[pos.index()]);
        let group_count = groups.len();
        let table = build_table_from_groups(groups);
        let words = table.len();
        for word in table.keys() {
            unique_words.insert(word.clone());
        }
        counts.push(PosCounts {
            groups: group_count,
            words,
        });
        tables.push(Arc::new(table));
    }
    let total_groups: usize = counts.iter().map(|counts| counts.groups).sum();
    let actual = WordNetCounts {
        noun: counts[0].clone(),
        verb: counts[1].clone(),
        adj: counts[2].clone(),
        adv: counts[3].clone(),
        groups: total_groups,
        unique_words: unique_words.len(),
    };
    if actual != manifest.baseline.wordnet {
        return Err(format!(
            "wordnet counts do not match manifest baseline: actual={actual:?} baseline={:?}",
            manifest.baseline.wordnet
        ));
    }
    let tables: [Arc<SynonymMap>; 4] = tables
        .try_into()
        .map_err(|_| "wordnet POS table count mismatch".to_owned())?;
    let counts: [PosCounts; 4] = counts
        .try_into()
        .map_err(|_| "wordnet POS count mismatch".to_owned())?;
    Ok(WordNetEmbedded {
        tables,
        counts,
        totals: actual,
    })
}

fn decompress_payload(compressed: &[u8], max: usize) -> Result<String, String> {
    let mut decoder = zstd::stream::read::Decoder::new(compressed)
        .map_err(|error| format!("zstd decoder initialization failed: {error}"))?;
    let mut bytes = Vec::new();
    decoder
        .by_ref()
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("zstd decompression failed: {error}"))?;
    if bytes.len() > max {
        return Err(format!(
            "embedded synonym payload exceeds the {max}-byte decompression bound"
        ));
    }
    String::from_utf8(bytes).map_err(|error| format!("embedded payload is not UTF-8: {error}"))
}

type ParsedSections = Vec<(&'static str, Vec<Vec<String>>)>;

fn parse_embedded_payload(
    text: &str,
    sections: &[(&'static str, GroupStyle)],
) -> Result<ParsedSections, String> {
    let mut lines = text.lines();
    let header = lines
        .next()
        .ok_or_else(|| "embedded synonym payload is empty".to_owned())?;
    if header != PAYLOAD_HEADER {
        return Err(format!(
            "unsupported embedded synonym payload header {header:?}"
        ));
    }
    let mut out: Vec<Vec<Vec<String>>> = vec![Vec::new(); sections.len()];
    let mut seen: Vec<HashSet<Vec<String>>> = vec![HashSet::new(); sections.len()];
    for (index, line) in lines.enumerate() {
        let line_no = index + 2;
        if line.is_empty() {
            return Err(format!("empty line at payload line {line_no}"));
        }
        let mut parts = line.split('\t');
        let section = parts
            .next()
            .ok_or_else(|| format!("missing section at payload line {line_no}"))?;
        let slot = sections
            .iter()
            .position(|(name, _)| *name == section)
            .ok_or_else(|| format!("unknown section {section:?} at payload line {line_no}"))?;
        let style = sections[slot].1;
        let words: Vec<String> = parts.map(str::to_owned).collect();
        let group = normalize_group(words, style).ok_or_else(|| {
            format!("invalid synonym group for section {section:?} at payload line {line_no}")
        })?;
        if !seen[slot].insert(group.clone()) {
            return Err(format!(
                "duplicate synonym group for section {section:?} at payload line {line_no}"
            ));
        }
        out[slot].push(group);
    }
    let mut result = Vec::with_capacity(sections.len());
    for (index, (name, _)) in sections.iter().enumerate() {
        if out[index].is_empty() {
            return Err(format!("embedded synonym section {name:?} is empty"));
        }
        result.push((*name, std::mem::take(&mut out[index])));
    }
    Ok(result)
}

pub(super) fn verify_integrity() -> Result<(), String> {
    let manifest = manifest()?;
    verify_asset(
        "hownet",
        HOWNET_ZST,
        manifest.hownet.compressed_bytes,
        &manifest.hownet.compressed_sha256,
        manifest.hownet.uncompressed_bytes,
        &manifest.hownet.uncompressed_sha256,
    )?;
    verify_asset(
        "wordnet",
        WORDNET_ZST,
        manifest.wordnet.compressed_bytes,
        &manifest.wordnet.compressed_sha256,
        manifest.wordnet.uncompressed_bytes,
        &manifest.wordnet.uncompressed_sha256,
    )?;
    Ok(())
}

fn verify_asset(
    label: &str,
    compressed: &[u8],
    expected_compressed_bytes: usize,
    expected_compressed_sha256: &str,
    expected_uncompressed_bytes: usize,
    expected_uncompressed_sha256: &str,
) -> Result<(), String> {
    if compressed.len() != expected_compressed_bytes {
        return Err(format!(
            "{label}.zst length {} does not match manifest {expected_compressed_bytes}",
            compressed.len()
        ));
    }
    if sha256_hex(compressed) != expected_compressed_sha256 {
        return Err(format!("{label}.zst sha256 does not match manifest"));
    }
    let text = decompress_payload(compressed, MAX_EMBEDDED_BYTES)?;
    if text.len() != expected_uncompressed_bytes {
        return Err(format!(
            "{label} payload length {} does not match manifest {expected_uncompressed_bytes}",
            text.len()
        ));
    }
    if sha256_hex(text.as_bytes()) != expected_uncompressed_sha256 {
        return Err(format!("{label} payload sha256 does not match manifest"));
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_payload_rejects_bad_header_and_empty_groups() {
        let sections = [("zh", GroupStyle::Han)];
        assert!(parse_embedded_payload("wrong\theader\n", &sections).is_err());
        let empty_group = format!("{PAYLOAD_HEADER}\nzh\n");
        assert!(parse_embedded_payload(&empty_group, &sections).is_err());
        let one_word = format!("{PAYLOAD_HEADER}\nzh\t维修\n");
        assert!(parse_embedded_payload(&one_word, &sections).is_err());
        let oversized = format!("{PAYLOAD_HEADER}\nzh\t{}\n", vec!["维修"; 13].join("\t"));
        assert!(parse_embedded_payload(&oversized, &sections).is_err());
        let wrong_version = "xgrass-kb-synonyms\t2\nzh\t维修\t修理\n";
        assert!(parse_embedded_payload(wrong_version, &sections).is_err());
        let ok = format!("{PAYLOAD_HEADER}\nzh\t修理\t维修\n");
        assert_eq!(
            parse_embedded_payload(&ok, &sections).unwrap()[0].1,
            vec![vec!["修理".to_owned(), "维修".to_owned()]]
        );
    }

    #[test]
    fn zstd_level_19_is_deterministic() {
        let payload = "xgrass-kb-synonyms\t1\nzh\t修理\t维修\n";
        let first = zstd::bulk::compress(payload.as_bytes(), 19).unwrap();
        let second = zstd::bulk::compress(payload.as_bytes(), 19).unwrap();
        assert_eq!(first, second);
        assert_eq!(decompress_payload(&first, 64).unwrap(), payload);
    }

    #[test]
    fn bounded_decompression_rejects_truncated_and_oversized_payloads() {
        let text = "x".repeat(64);
        let compressed = zstd::bulk::compress(text.as_bytes(), 3).unwrap();
        assert!(decompress_payload(&compressed, 16).is_err());
        assert_eq!(decompress_payload(&compressed, 64).unwrap(), text);
        assert!(decompress_payload(&compressed[..compressed.len() / 2], 64).is_err());
        assert!(decompress_payload(&[], 64).is_err());
    }

    #[test]
    fn corrupt_embedded_asset_is_reported() {
        let manifest = manifest().unwrap();
        let mut truncated = HOWNET_ZST.to_vec();
        truncated.truncate(truncated.len() / 3);
        assert!(load_hownet_from_bytes(&truncated, manifest).is_err());
        let mut wrong_manifest = manifest.clone();
        wrong_manifest.hownet.compressed_bytes += 1;
        assert!(load_hownet_from_bytes(HOWNET_ZST, &wrong_manifest).is_err());
        let mut wrong_baseline = manifest.clone();
        wrong_baseline.baseline.hownet.zh_groups += 1;
        assert!(load_hownet_from_bytes(HOWNET_ZST, &wrong_baseline).is_err());
        let mut truncated_wordnet = WORDNET_ZST.to_vec();
        truncated_wordnet.truncate(truncated_wordnet.len() / 3);
        assert!(load_wordnet_from_bytes(&truncated_wordnet, manifest).is_err());
        assert!(parse_embedded_payload(
            "xgrass-kb-synonyms\t1\nzh\t维修\t修理\n",
            &[("zh", GroupStyle::Han), ("en", GroupStyle::HowNetEn),]
        )
        .is_err());
    }
}
