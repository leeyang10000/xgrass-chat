//! Shapes shared by the embedded resource generator and runtime loader.

use serde::{Deserialize, Serialize};

/// Version of the compressed resource payload and manifest.
pub const FORMAT_VERSION: u32 = 1;
/// First line of every decompressed embedded payload.
pub const PAYLOAD_HEADER: &str = "xgrass-kb-synonyms\t1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SynonymManifest {
    pub format_version: u32,
    pub generator: GeneratorInfo,
    pub baseline: Baseline,
    pub hownet: HowNetManifest,
    pub wordnet: WordNetManifest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratorInfo {
    pub tool: String,
    pub command: String,
    pub zstd: String,
    pub compression_level: i32,
    pub retrieved: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Baseline {
    pub hownet: HowNetCounts,
    pub wordnet: WordNetCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HowNetCounts {
    pub zh_groups: usize,
    pub zh_words: usize,
    pub en_groups: usize,
    pub en_words: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PosCounts {
    pub groups: usize,
    pub words: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordNetCounts {
    pub noun: PosCounts,
    pub verb: PosCounts,
    pub adj: PosCounts,
    pub adv: PosCounts,
    pub groups: usize,
    pub unique_words: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SentinelPair {
    pub query: String,
    pub synonym: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HowNetSentinels {
    pub zh: Vec<SentinelPair>,
    pub en: Vec<SentinelPair>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordNetSentinels {
    pub noun: Vec<SentinelPair>,
    pub verb: Vec<SentinelPair>,
    pub adj: Vec<SentinelPair>,
    pub adv: Vec<SentinelPair>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HowNetSourceInfo {
    pub name: String,
    pub version: String,
    pub download_url: String,
    pub download_page: String,
    pub retrieved: String,
    pub archive: String,
    pub archive_bytes: u64,
    pub archive_sha256: String,
    pub file: String,
    pub file_bytes: u64,
    pub file_sha256: String,
    pub encoding: String,
    pub license: String,
    pub license_file: String,
    pub license_sha256: String,
    pub citation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordNetSourceInfo {
    pub name: String,
    pub version: String,
    pub download_url: String,
    pub download_page: String,
    pub retrieved: String,
    pub archive: String,
    pub archive_bytes: u64,
    pub archive_sha256: String,
    pub directory: String,
    pub encoding: String,
    pub license: String,
    pub license_file: String,
    pub license_sha256: String,
    pub citation: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HowNetLangStats {
    pub invalid_word_records: usize,
    pub distinct_defs: usize,
    pub singleton_groups: usize,
    pub oversized_groups: usize,
    pub duplicate_groups: usize,
    pub valid_groups: usize,
    pub valid_words: usize,
    pub invalid_word_sample: Option<String>,
    pub singleton_sample: Vec<String>,
    pub oversized_sample: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HowNetStats {
    pub raw_records: usize,
    pub blank_def_records: usize,
    pub zh: HowNetLangStats,
    pub en: HowNetLangStats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HowNetManifest {
    pub format_version: u32,
    pub source: HowNetSourceInfo,
    pub asset: String,
    pub compressed_bytes: usize,
    pub compressed_sha256: String,
    pub uncompressed_bytes: usize,
    pub uncompressed_sha256: String,
    pub stats: HowNetStats,
    pub baseline: HowNetCounts,
    pub sentinels: HowNetSentinels,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WordNetFileStats {
    pub lines: usize,
    pub non_record_lines: usize,
    pub synset_records: usize,
    pub malformed_records: usize,
    pub short_groups: usize,
    pub oversized_groups: usize,
    pub duplicate_groups: usize,
    pub valid_groups: usize,
    pub valid_words: usize,
    pub short_sample: Vec<String>,
    pub oversized_sample: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordNetFileInfo {
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    pub stats: WordNetFileStats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordNetFiles {
    pub noun: WordNetFileInfo,
    pub verb: WordNetFileInfo,
    pub adj: WordNetFileInfo,
    pub adv: WordNetFileInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordNetStats {
    pub files: WordNetFiles,
    pub groups: usize,
    pub unique_words: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordNetManifest {
    pub format_version: u32,
    pub source: WordNetSourceInfo,
    pub asset: String,
    pub compressed_bytes: usize,
    pub compressed_sha256: String,
    pub uncompressed_bytes: usize,
    pub uncompressed_sha256: String,
    pub stats: WordNetStats,
    pub baseline: WordNetCounts,
    pub sentinels: WordNetSentinels,
}
