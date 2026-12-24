//! Deterministic converter for the checked-in HowNet/WordNet synonym assets.
//!
//! Run explicitly by a maintainer with local copies of the source files:
//! `cargo run --locked -p xgrass-core --features kb-synonyms-generator \
//!  --example build_kb_synonyms -- --hownet <HowNet.txt> \
//!  --wordnet <WordNet-3.0/dict> --output crates/xgrass-core/assets/synonyms \
//!  --retrieved YYYY-MM-DD`.
//!
//! This module is not part of the harness binary and never downloads data.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::manifest::{
    Baseline, GeneratorInfo, HowNetCounts, HowNetManifest, HowNetSentinels, HowNetSourceInfo,
    HowNetStats, PosCounts, SentinelPair, SynonymManifest, WordNetCounts, WordNetFileInfo,
    WordNetFileStats, WordNetFiles, WordNetManifest, WordNetSentinels, WordNetSourceInfo,
    WordNetStats, FORMAT_VERSION, PAYLOAD_HEADER,
};
use super::{
    decode_text, groups_from_hownet_with_stats, match_query, parse_hownet_classic,
    parse_wordnet_text, quote_tokens, tokenize, Lexicon, WordNetPos, MAX_EMBEDDED_BYTES,
};

const HOWNET_TXT_SHA256: &str = "445a6d227e7a0cb5d8272b086cae53734047d85db2d5db98b7eb5b55aca16db6";
const HOWNET_TXT_BYTES: u64 = 55_993_368;
const HOWNET_ARCHIVE_SHA256: &str =
    "28e5abf27d430fa204314dee0fa3d4275db1bf84433acc984dc3bb3e6d8df4fb";
const HOWNET_ARCHIVE_BYTES: u64 = 8_434_509;
const HOWNET_LICENSE_SHA256: &str =
    "e4bab5047c1a36cf978ed1fb564531a7383c4b28a14e6da27c773c5fce8cb49c";
const HOWNET_LICENSE: &str = include_str!("../../../assets/synonyms/licenses/OpenHowNet-MIT.txt");

const WORDNET_ARCHIVE_SHA256: &str =
    "640db279c949a88f61f851dd54ebbb22d003f8b90b85267042ef85a3781d3a52";
const WORDNET_ARCHIVE_BYTES: u64 = 11_537_239;
const WORDNET_LICENSE_SHA256: &str =
    "7731175a77952e259390b496fab905e57118b8d19ad3a8383c67eee724ff443f";
const ZSTD_LEVEL: i32 = 19;
const ZSTD_VERSION: &str = "zstd 0.13.6 (libzstd 1.6.0); level 19";
const TOOL: &str =
    "crates/xgrass-core/examples/build_kb_synonyms.rs (feature kb-synonyms-generator)";
const COMMAND: &str = "cargo run --locked -p xgrass-core --features kb-synonyms-generator --example build_kb_synonyms -- --hownet <path/to/HowNet.txt> --wordnet <path/to/WordNet-3.0/dict> --output crates/xgrass-core/assets/synonyms --retrieved <YYYY-MM-DD>";

const WORDNET_FILES: [(&str, &str, &str, u64); 4] = [
    (
        "noun",
        "data.noun",
        "489f145e0f68877c0be5bd0eb4117adaaac52f38f6204eb8d85dbe2158b614cc",
        15_300_280,
    ),
    (
        "verb",
        "data.verb",
        "7fff397e93b4fb152fdaee116747cf1c40d7badedccb4b63f5503e8e962d9102",
        2_772_517,
    ),
    (
        "adj",
        "data.adj",
        "f24b635368be441501c9b8001e9271fd3b30b203f00d91e332979e6f8fe35646",
        3_155_426,
    ),
    (
        "adv",
        "data.adv",
        "e66dbbda0e0359e41b7f225bff71dd0c263dc7c66c1b61abc9ba334973d92979",
        516_696,
    ),
];

const HOWNET_ZH_SENTINELS: [(&str, &str); 4] = [
    ("维修", "保养"),
    ("故障", "毛病"),
    ("手册", "便览"),
    ("电脑", "服务器"),
];
const HOWNET_EN_SENTINELS: [(&str, &str); 1] = [("error", "blunder")];
const WORDNET_SENTINELS: [(&str, &str); 4] = [
    ("automobile", "motorcar"),
    ("inhale", "inspire"),
    ("happy", "glad"),
    ("quickly", "speedily"),
];

pub fn run_from_args(args: Vec<String>) -> Result<(), String> {
    let mut hownet = None;
    let mut wordnet = None;
    let mut output = None;
    let mut retrieved = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--hownet" => hownet = Some(next_value(&args, &mut index, "--hownet")?),
            "--wordnet" => wordnet = Some(next_value(&args, &mut index, "--wordnet")?),
            "--output" => output = Some(next_value(&args, &mut index, "--output")?),
            "--retrieved" => retrieved = Some(next_value(&args, &mut index, "--retrieved")?),
            "--help" | "-h" => {
                println!("usage: {COMMAND}");
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        index += 1;
    }
    let hownet = PathBuf::from(hownet.ok_or("--hownet is required")?);
    let wordnet = PathBuf::from(wordnet.ok_or("--wordnet is required")?);
    let output = PathBuf::from(output.ok_or("--output is required")?);
    let retrieved = retrieved.ok_or("--retrieved YYYY-MM-DD is required")?;
    validate_retrieved(&retrieved)?;
    generate(&hownet, &wordnet, &output, &retrieved)
}

fn next_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn validate_retrieved(value: &str) -> Result<(), String> {
    let bytes = value.as_bytes();
    let valid = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit());
    if valid {
        Ok(())
    } else {
        Err(format!("--retrieved must be YYYY-MM-DD, got {value:?}"))
    }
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

fn require_source(
    bytes: &[u8],
    label: &str,
    expected_bytes: u64,
    expected_sha256: &str,
) -> Result<(), String> {
    if bytes.len() as u64 != expected_bytes {
        return Err(format!(
            "{label} is {} bytes; expected audited {expected_bytes}",
            bytes.len()
        ));
    }
    let actual = sha256_hex(bytes);
    if actual != expected_sha256 {
        return Err(format!(
            "{label} sha256 {actual} does not match audited {expected_sha256}"
        ));
    }
    Ok(())
}

fn build_payload(sections: &[(&str, &[Vec<String>])]) -> Result<String, String> {
    let mut payload = String::from(PAYLOAD_HEADER);
    payload.push('\n');
    for (section, groups) in sections {
        if groups.is_empty() {
            return Err(format!("section {section} has no valid groups"));
        }
        for group in *groups {
            if group.len() < 2 || group.len() > super::MAX_GROUP {
                return Err(format!("section {section} contains an invalid group"));
            }
            payload.push_str(section);
            for word in group {
                payload.push('\t');
                payload.push_str(word);
            }
            payload.push('\n');
        }
    }
    if payload.len() > MAX_EMBEDDED_BYTES {
        return Err(format!(
            "uncompressed payload is {} bytes, above the {MAX_EMBEDDED_BYTES}-byte bound",
            payload.len()
        ));
    }
    Ok(payload)
}

fn sentinel_pair(query: &str, synonym: &str) -> SentinelPair {
    SentinelPair {
        query: query.to_owned(),
        synonym: synonym.to_owned(),
    }
}

fn sentinel_expands(lexicon: &Lexicon, pair: &SentinelPair) -> bool {
    let Some(expression) = match_query(&pair.query, lexicon) else {
        return false;
    };
    let expected = quote_tokens(&tokenize(&pair.synonym)).unwrap_or_default();
    !expected.is_empty() && expression.contains(&expected)
}

fn count_unique(groups: &[Vec<String>]) -> usize {
    let mut words = HashSet::new();
    for group in groups {
        for word in group {
            words.insert(word.as_str());
        }
    }
    words.len()
}

fn compress(payload: &str) -> Result<Vec<u8>, String> {
    zstd::bulk::compress(payload.as_bytes(), ZSTD_LEVEL)
        .map_err(|error| format!("zstd compression failed: {error}"))
}

fn generate(
    hownet_path: &Path,
    wordnet_dir: &Path,
    output_dir: &Path,
    retrieved: &str,
) -> Result<(), String> {
    // HowNet.
    let hownet_bytes = fs::read(hownet_path)
        .map_err(|error| format!("read {}: {error}", hownet_path.display()))?;
    require_source(
        &hownet_bytes,
        "HowNet.txt",
        HOWNET_TXT_BYTES,
        HOWNET_TXT_SHA256,
    )?;
    let hownet_text = decode_text(&hownet_bytes)?;
    let hownet_records = parse_hownet_classic(&hownet_text);
    let ((zh_groups, en_groups), hownet_stats) = groups_from_hownet_with_stats(hownet_records);
    let hownet_payload = build_payload(&[("zh", &zh_groups), ("en", &en_groups)])?;
    let hownet_counts = HowNetCounts {
        zh_groups: zh_groups.len(),
        zh_words: count_unique(&zh_groups),
        en_groups: en_groups.len(),
        en_words: count_unique(&en_groups),
    };
    if hownet_stats.zh.valid_groups != hownet_counts.zh_groups
        || hownet_stats.zh.valid_words != hownet_counts.zh_words
        || hownet_stats.en.valid_groups != hownet_counts.en_groups
        || hownet_stats.en.valid_words != hownet_counts.en_words
    {
        return Err("HowNet statistics disagree with generated groups".into());
    }
    validate_hownet_stats(&hownet_stats)?;

    // WordNet and its license.
    let wordnet_license_path = wordnet_dir
        .parent()
        .ok_or_else(|| {
            format!(
                "{} has no parent directory for LICENSE",
                wordnet_dir.display()
            )
        })?
        .join("LICENSE");
    let wordnet_license = fs::read(&wordnet_license_path)
        .map_err(|error| format!("read {}: {error}", wordnet_license_path.display()))?;
    require_source(
        &wordnet_license,
        "WordNet LICENSE",
        1_625,
        WORDNET_LICENSE_SHA256,
    )?;

    let mut groups_by_pos: [Vec<Vec<String>>; 4] = Default::default();
    let mut stats_by_pos: [WordNetFileStats; 4] = Default::default();
    let mut file_info: Vec<WordNetFileInfo> = Vec::with_capacity(4);
    for (slot, pos) in WordNetPos::ALL.into_iter().enumerate() {
        let (_, file_name, expected_sha256, expected_bytes) = WORDNET_FILES[slot];
        let path = wordnet_dir.join(file_name);
        let bytes = fs::read(&path).map_err(|error| format!("read {}: {error}", path.display()))?;
        require_source(&bytes, file_name, expected_bytes, expected_sha256)?;
        let text = decode_text(&bytes)?;
        let parsed = parse_wordnet_text(&text);
        if parsed.groups.is_empty() {
            return Err(format!("{file_name} produced no valid synonym groups"));
        }
        groups_by_pos[pos.index()] = parsed.groups;
        stats_by_pos[pos.index()] = parsed.stats.clone();
        file_info.push(WordNetFileInfo {
            file: file_name.to_owned(),
            bytes: bytes.len() as u64,
            sha256: sha256_hex(&bytes),
            stats: parsed.stats,
        });
    }
    let wordnet_payload = build_payload(&[
        ("noun", &groups_by_pos[WordNetPos::Noun.index()]),
        ("verb", &groups_by_pos[WordNetPos::Verb.index()]),
        ("adj", &groups_by_pos[WordNetPos::Adj.index()]),
        ("adv", &groups_by_pos[WordNetPos::Adv.index()]),
    ])?;
    let mut pos_counts: [PosCounts; 4] = Default::default();
    let mut unique_wordnet: HashSet<&str> = HashSet::new();
    for pos in WordNetPos::ALL {
        let groups = &groups_by_pos[pos.index()];
        pos_counts[pos.index()] = PosCounts {
            groups: groups.len(),
            words: count_unique(groups),
        };
        for group in groups {
            for word in group {
                unique_wordnet.insert(word.as_str());
            }
        }
        if pos_counts[pos.index()].words != stats_by_pos[pos.index()].valid_words
            || pos_counts[pos.index()].groups != stats_by_pos[pos.index()].valid_groups
        {
            return Err(format!(
                "WordNet {} statistics disagree with generated groups",
                pos.label()
            ));
        }
    }
    let wordnet_counts = WordNetCounts {
        noun: pos_counts[0].clone(),
        verb: pos_counts[1].clone(),
        adj: pos_counts[2].clone(),
        adv: pos_counts[3].clone(),
        groups: pos_counts.iter().map(|counts| counts.groups).sum(),
        unique_words: unique_wordnet.len(),
    };
    let files: [WordNetFileInfo; 4] = file_info
        .try_into()
        .map_err(|_| "internal WordNet file metadata count mismatch".to_owned())?;

    // Validate every manifest sentinel against the generated production data.
    let mut hownet_lexicon = Lexicon::empty();
    hownet_lexicon.add_groups(zh_groups.clone(), true);
    hownet_lexicon.add_groups(en_groups.clone(), false);
    let mut wordnet_lexicon = Lexicon::empty();
    let mut per_pos_lexicons: Vec<Lexicon> = Vec::with_capacity(4);
    for pos in WordNetPos::ALL {
        let groups = &groups_by_pos[pos.index()];
        let mut pos_lexicon = Lexicon::empty();
        pos_lexicon.add_groups(groups.clone(), false);
        if pos_lexicon.is_empty() {
            return Err(format!("WordNet {} lexicon is empty", pos.label()));
        }
        per_pos_lexicons.push(pos_lexicon);
        wordnet_lexicon.add_groups(groups.clone(), false);
    }
    let mut zh_sentinels = Vec::new();
    for (query, synonym) in HOWNET_ZH_SENTINELS {
        let pair = sentinel_pair(query, synonym);
        if !sentinel_expands(&hownet_lexicon, &pair) {
            return Err(format!(
                "HowNet zh sentinel {query:?} -> {synonym:?} does not expand"
            ));
        }
        zh_sentinels.push(pair);
    }
    let mut en_sentinels = Vec::new();
    for (query, synonym) in HOWNET_EN_SENTINELS {
        let pair = sentinel_pair(query, synonym);
        if !sentinel_expands(&hownet_lexicon, &pair) {
            return Err(format!(
                "HowNet en sentinel {query:?} -> {synonym:?} does not expand"
            ));
        }
        if sentinel_expands(&wordnet_lexicon, &pair) {
            return Err(format!(
                "HowNet en sentinel {query:?} -> {synonym:?} also expands via WordNet; choose a HowNet-only pair"
            ));
        }
        en_sentinels.push(pair);
    }
    let mut wordnet_sentinel_lists: [Vec<SentinelPair>; 4] = Default::default();
    for (slot, pos) in WordNetPos::ALL.into_iter().enumerate() {
        let (query, synonym) = WORDNET_SENTINELS[slot];
        let pair = sentinel_pair(query, synonym);
        if !sentinel_expands(&per_pos_lexicons[pos.index()], &pair) {
            return Err(format!(
                "WordNet {} sentinel {query:?} -> {synonym:?} does not expand",
                pos.label()
            ));
        }
        if sentinel_expands(&hownet_lexicon, &pair) {
            return Err(format!(
                "WordNet {} sentinel {query:?} -> {synonym:?} also expands via HowNet; choose a WordNet-only pair",
                pos.label()
            ));
        }
        wordnet_sentinel_lists[pos.index()].push(pair);
    }
    let wordnet_sentinels = WordNetSentinels {
        noun: std::mem::take(&mut wordnet_sentinel_lists[0]),
        verb: std::mem::take(&mut wordnet_sentinel_lists[1]),
        adj: std::mem::take(&mut wordnet_sentinel_lists[2]),
        adv: std::mem::take(&mut wordnet_sentinel_lists[3]),
    };

    // Assets.
    let hownet_compressed = compress(&hownet_payload)?;
    let wordnet_compressed = compress(&wordnet_payload)?;
    let hownet_manifest = HowNetManifest {
        format_version: FORMAT_VERSION,
        source: HowNetSourceInfo {
            name: "OpenHowNet core HowNet dictionary (HowNet.txt)".into(),
            version: "OpenHowNet core data snapshot, 237,974 entries (OSS Last-Modified 2021-10-12)"
                .into(),
            download_url: "https://thunlp.oss-cn-qingdao.aliyuncs.com/OpenHowNet/HowNet.zip"
                .into(),
            download_page: "https://openhownet.thunlp.org/download".into(),
            retrieved: retrieved.to_owned(),
            archive: "HowNet.zip".into(),
            archive_bytes: HOWNET_ARCHIVE_BYTES,
            archive_sha256: HOWNET_ARCHIVE_SHA256.into(),
            file: "HowNet.txt".into(),
            file_bytes: HOWNET_TXT_BYTES,
            file_sha256: HOWNET_TXT_SHA256.into(),
            encoding: "UTF-8 (no BOM)".into(),
            license:
                "MIT (OpenHowNet Data Open Source Usage Agreement; Copyright (c) 2019 THUNLP)"
                    .into(),
            license_file: "licenses/OpenHowNet-MIT.txt".into(),
            license_sha256: HOWNET_LICENSE_SHA256.into(),
            citation:
                "Qi, Yang, Liu, Dong, Sun, Dong. 2019. OpenHowNet: An Open Sememe-based Lexical Knowledge Base. arXiv:1901.09957."
                    .into(),
        },
        asset: "hownet.zst".into(),
        compressed_bytes: hownet_compressed.len(),
        compressed_sha256: sha256_hex(&hownet_compressed),
        uncompressed_bytes: hownet_payload.len(),
        uncompressed_sha256: sha256_hex(hownet_payload.as_bytes()),
        stats: hownet_stats,
        baseline: hownet_counts.clone(),
        sentinels: HowNetSentinels {
            zh: zh_sentinels,
            en: en_sentinels,
        },
    };
    let wordnet_manifest = WordNetManifest {
        format_version: FORMAT_VERSION,
        source: WordNetSourceInfo {
            name: "Princeton WordNet 3.0 dictionary data files".into(),
            version: "WordNet 3.0 (WordNet-3.0.tar.gz)".into(),
            download_url: "https://wordnetcode.princeton.edu/3.0/WordNet-3.0.tar.gz".into(),
            download_page: "https://wordnet.princeton.edu/download/current-version".into(),
            retrieved: retrieved.to_owned(),
            archive: "WordNet-3.0.tar.gz".into(),
            archive_bytes: WORDNET_ARCHIVE_BYTES,
            archive_sha256: WORDNET_ARCHIVE_SHA256.into(),
            directory: "WordNet-3.0/dict".into(),
            encoding: "UTF-8".into(),
            license:
                "WordNet 3.0 License (Copyright 2006 by Princeton University; redistribution permitted with copyright, license and disclaimer)"
                    .into(),
            license_file: "licenses/WordNet-3.0-LICENSE.txt".into(),
            license_sha256: WORDNET_LICENSE_SHA256.into(),
            citation: "Princeton University. 2006. WordNet 3.0.".into(),
        },
        asset: "wordnet.zst".into(),
        compressed_bytes: wordnet_compressed.len(),
        compressed_sha256: sha256_hex(&wordnet_compressed),
        uncompressed_bytes: wordnet_payload.len(),
        uncompressed_sha256: sha256_hex(wordnet_payload.as_bytes()),
        stats: WordNetStats {
            files: WordNetFiles {
                noun: files[0].clone(),
                verb: files[1].clone(),
                adj: files[2].clone(),
                adv: files[3].clone(),
            },
            groups: wordnet_counts.groups,
            unique_words: wordnet_counts.unique_words,
        },
        baseline: wordnet_counts.clone(),
        sentinels: wordnet_sentinels,
    };
    let manifest = SynonymManifest {
        format_version: FORMAT_VERSION,
        generator: GeneratorInfo {
            tool: TOOL.into(),
            command: COMMAND.into(),
            zstd: ZSTD_VERSION.into(),
            compression_level: ZSTD_LEVEL,
            retrieved: retrieved.to_owned(),
        },
        baseline: Baseline {
            hownet: hownet_counts,
            wordnet: wordnet_counts,
        },
        hownet: hownet_manifest,
        wordnet: wordnet_manifest,
    };

    // Write assets, licenses and manifest.
    let licenses_dir = output_dir.join("licenses");
    fs::create_dir_all(&licenses_dir)
        .map_err(|error| format!("create {}: {error}", licenses_dir.display()))?;
    fs::write(
        licenses_dir.join("OpenHowNet-MIT.txt"),
        HOWNET_LICENSE.as_bytes(),
    )
    .map_err(|error| format!("write OpenHowNet license: {error}"))?;
    fs::write(
        licenses_dir.join("WordNet-3.0-LICENSE.txt"),
        &wordnet_license,
    )
    .map_err(|error| format!("write WordNet license: {error}"))?;
    fs::write(output_dir.join("hownet.zst"), &hownet_compressed)
        .map_err(|error| format!("write hownet.zst: {error}"))?;
    fs::write(output_dir.join("wordnet.zst"), &wordnet_compressed)
        .map_err(|error| format!("write wordnet.zst: {error}"))?;
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|error| format!("serialize manifest: {error}"))?;
    fs::write(
        output_dir.join("manifest.json"),
        format!("{manifest_json}\n"),
    )
    .map_err(|error| format!("write manifest.json: {error}"))?;

    println!(
        "wrote {} ({} -> {} bytes) and {} ({} -> {} bytes)",
        manifest.hownet.asset,
        manifest.hownet.uncompressed_bytes,
        manifest.hownet.compressed_bytes,
        manifest.wordnet.asset,
        manifest.wordnet.uncompressed_bytes,
        manifest.wordnet.compressed_bytes,
    );
    println!(
        "HowNet: zh {} groups / {} words, en {} groups / {} words",
        manifest.baseline.hownet.zh_groups,
        manifest.baseline.hownet.zh_words,
        manifest.baseline.hownet.en_groups,
        manifest.baseline.hownet.en_words
    );
    println!(
        "WordNet: noun {} / {}, verb {} / {}, adj {} / {}, adv {} / {} synsets/words",
        manifest.baseline.wordnet.noun.groups,
        manifest.baseline.wordnet.noun.words,
        manifest.baseline.wordnet.verb.groups,
        manifest.baseline.wordnet.verb.words,
        manifest.baseline.wordnet.adj.groups,
        manifest.baseline.wordnet.adj.words,
        manifest.baseline.wordnet.adv.groups,
        manifest.baseline.wordnet.adv.words,
    );
    Ok(())
}

fn validate_hownet_stats(stats: &HowNetStats) -> Result<(), String> {
    for (label, lang) in [("zh", &stats.zh), ("en", &stats.en)] {
        if lang.distinct_defs
            != lang.singleton_groups
                + lang.oversized_groups
                + lang.duplicate_groups
                + lang.valid_groups
        {
            return Err(format!(
                "HowNet {label} filtering reasons do not add up to distinct defs"
            ));
        }
        if lang.valid_words == 0 || lang.valid_groups == 0 {
            return Err(format!("HowNet {label} has no valid synonym groups"));
        }
    }
    if stats.raw_records == 0 {
        return Err("HowNet source has no records".into());
    }
    Ok(())
}
