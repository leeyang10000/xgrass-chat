#!/usr/bin/env node
// Verify the checked-in embedded HowNet/WordNet assets without network access.
// CI and publish workflows run this before building or releasing xgrass-harness;
// it never downloads or regenerates dictionaries.

import { createHash } from "node:crypto";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { zstdDecompressSync } from "node:zlib";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const ASSETS = join(ROOT, "crates", "xgrass-core", "assets", "synonyms");
const HEADER = "xgrass-kb-synonyms\t1";
const FLOORS = {
  hownet: { zh_groups: 12000, zh_words: 40000, en_groups: 6500, en_words: 20000 },
  wordnet: {
    noun: { groups: 39000, words: 88000 },
    verb: { groups: 5000, words: 8000 },
    adj: { groups: 6000, words: 13000 },
    adv: { groups: 1000, words: 2500 },
    groups: 52000,
    unique_words: 100000,
  },
};

function fail(message) {
  throw new Error(`verify-kb-synonyms: ${message}`);
}

function sha256(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

function assert(condition, message) {
  if (!condition) fail(message);
}

function checkCounts(label, stats, baseline) {
  for (const [field, value] of Object.entries(baseline)) {
    assert(stats[field] === value, `${label}.${field}: stats ${stats[field]} != baseline ${value}`);
    const floor = FLOORS[label === "hownet" ? "hownet" : "wordnet"]?.[field];
    if (floor !== undefined) {
      assert(value >= floor, `${label}.${field} ${value} is below reviewed floor ${floor}`);
    }
  }
}

function parseAsset(bytes, manifestEntry, label) {
  assert(bytes.length === manifestEntry.compressed_bytes, `${label} compressed size mismatch`);
  assert(sha256(bytes) === manifestEntry.compressed_sha256, `${label} compressed sha256 mismatch`);
  const text = zstdDecompressSync(bytes);
  assert(text.length === manifestEntry.uncompressed_bytes, `${label} uncompressed size mismatch`);
  assert(sha256(text) === manifestEntry.uncompressed_sha256, `${label} uncompressed sha256 mismatch`);
  const lines = text.toString("utf8").split("\n");
  if (lines.at(-1) === "") lines.pop();
  assert(lines.shift() === HEADER, `${label} payload header/version mismatch`);
  return lines;
}

function validateGroups(lines, sections, styles, baseline, label) {
  const groups = Object.fromEntries(sections.map((section) => [section, []]));
  const seen = Object.fromEntries(sections.map((section) => [section, new Set()]));
  for (const [index, line] of lines.entries()) {
    const lineNo = index + 2;
    assert(line.length > 0, `${label} line ${lineNo} is empty`);
    const parts = line.split("\t");
    const section = parts.shift();
    assert(section in groups, `${label} line ${lineNo} has unknown section ${JSON.stringify(section)}`);
    assert(parts.length >= 2 && parts.length <= 12, `${label} line ${lineNo} group size ${parts.length}`);
    for (let i = 0; i < parts.length; i += 1) {
      const word = parts[i];
      assert(word.length > 0, `${label} line ${lineNo} has empty word`);
      if (styles[section] === "zh") {
        assert(/^\p{Script=Han}+$/u.test(word) && [...word].length >= 2, `${label} line ${lineNo} invalid zh word ${word}`);
      } else if (styles[section] === "en") {
        assert(/^[a-z']{2,32}$/.test(word), `${label} line ${lineNo} invalid en word ${word}`);
      } else {
        assert(
          [...word].length >= 2 &&
            word === word.trim() &&
            word === word.toLowerCase() &&
            !/[0-9\p{Cc}]/u.test(word),
          `${label} line ${lineNo} invalid wordnet word ${word}`,
        );
      }
      if (i > 0) assert(parts[i - 1] < parts[i], `${label} line ${lineNo} words are not sorted/unique`);
    }
    const key = parts.join("\t");
    assert(!seen[section].has(key), `${label} line ${lineNo} duplicates a group in ${section}`);
    seen[section].add(key);
    groups[section].push(parts);
  }
  const counts = {};
  const uniqueWords = Object.fromEntries(sections.map((section) => [section, new Set()]));
  for (const section of sections) {
    assert(groups[section].length > 0, `${label} section ${section} is empty`);
    counts[section] = { groups: groups[section].length, words: new Set(groups[section].flat()).size };
    for (const word of groups[section].flat()) uniqueWords[section].add(word);
  }
  return { groups, counts, uniqueWords };
}

function validateSentinels(groups, sentinels, label) {
  for (const [section, pairs] of Object.entries(sentinels)) {
    assert(Array.isArray(pairs) && pairs.length > 0, `${label} ${section} has no sentinels`);
    for (const pair of pairs) {
      assert(typeof pair.query === "string" && pair.query.length > 0, `${label} ${section} empty query`);
      assert(typeof pair.synonym === "string" && pair.synonym.length > 0, `${label} ${section} empty synonym`);
      assert(
        groups[section].some((group) => group.includes(pair.query) && group.includes(pair.synonym)),
        `${label} ${section} sentinel ${JSON.stringify(pair)} is not a synonym group`,
      );
    }
  }
}

function main() {
  const manifest = JSON.parse(readFileSync(join(ASSETS, "manifest.json"), "utf8"));
  assert(manifest.format_version === 1, `unsupported manifest format_version ${manifest.format_version}`);
  assert(manifest.hownet.format_version === 1 && manifest.wordnet.format_version === 1, "source format_version mismatch");
  assert(manifest.generator?.tool?.includes("build_kb_synonyms"), "missing generator tool");
  assert(manifest.generator?.command?.includes("--locked"), "generator command is not lockfile-pinned");
  assert(manifest.generator?.zstd?.includes("0.13.6"), "zstd version is not pinned to the workspace crate");
  assert(manifest.baseline && manifest.hownet.baseline && manifest.wordnet.baseline, "missing baseline");

  checkCounts("hownet", manifest.hownet.baseline, manifest.baseline.hownet);
  for (const field of ["groups", "unique_words"]) {
    assert(
      manifest.wordnet.baseline[field] === manifest.baseline.wordnet[field],
      `wordnet.${field} baseline mismatch`,
    );
  }
  assert(
    manifest.wordnet.baseline.groups >= FLOORS.wordnet.groups,
    `wordnet.groups ${manifest.wordnet.baseline.groups} < ${FLOORS.wordnet.groups}`,
  );
  assert(
    manifest.wordnet.baseline.unique_words >= FLOORS.wordnet.unique_words,
    `wordnet.unique_words ${manifest.wordnet.baseline.unique_words} < ${FLOORS.wordnet.unique_words}`,
  );
  for (const pos of ["noun", "verb", "adj", "adv"]) {
    const floor = FLOORS.wordnet[pos];
    const counts = manifest.baseline.wordnet[pos];
    assert(counts.groups >= floor.groups, `wordnet.${pos}.groups ${counts.groups} < ${floor.groups}`);
    assert(counts.words >= floor.words, `wordnet.${pos}.words ${counts.words} < ${floor.words}`);
  }
  assert(manifest.baseline.wordnet.groups >= FLOORS.wordnet.groups, "wordnet groups below floor");
  assert(manifest.baseline.wordnet.unique_words >= FLOORS.wordnet.unique_words, "wordnet unique_words below floor");
  assert(
    manifest.baseline.wordnet.groups ===
      ["noun", "verb", "adj", "adv"].reduce((sum, pos) => sum + manifest.baseline.wordnet[pos].groups, 0),
    "wordnet total groups mismatch",
  );

  const hownetStats = manifest.hownet.stats;
  assert(hownetStats.raw_records >= 200000, "hownet raw_records below reviewed floor");
  assert(hownetStats.zh.valid_groups === manifest.baseline.hownet.zh_groups, "hownet zh_groups mismatch");
  assert(hownetStats.zh.valid_words === manifest.baseline.hownet.zh_words, "hownet zh_words mismatch");
  assert(hownetStats.en.valid_groups === manifest.baseline.hownet.en_groups, "hownet en_groups mismatch");
  assert(hownetStats.en.valid_words === manifest.baseline.hownet.en_words, "hownet en_words mismatch");
  for (const lang of ["zh", "en"]) {
    const stats = hownetStats[lang];
    assert(stats.oversized_groups > 0 && stats.singleton_groups > 0, `hownet ${lang} filtering baseline missing`);
    assert(
      stats.distinct_defs ===
        stats.singleton_groups + stats.oversized_groups + stats.duplicate_groups + stats.valid_groups,
      `hownet ${lang} filtering reasons do not add up`,
    );
  }

  for (const pos of ["noun", "verb", "adj", "adv"]) {
    const file = manifest.wordnet.stats.files[pos];
    const stats = file.stats;
    const baseline = manifest.baseline.wordnet[pos];
    assert(file.sha256?.length === 64, `wordnet ${pos} source sha256 missing`);
    assert(file.bytes > 0, `wordnet ${pos} source bytes missing`);
    assert(stats.valid_groups === baseline.groups, `wordnet ${pos} groups mismatch`);
    assert(stats.valid_words === baseline.words, `wordnet ${pos} words mismatch`);
    assert(
      stats.synset_records ===
        stats.malformed_records + stats.short_groups + stats.oversized_groups + stats.duplicate_groups + stats.valid_groups,
      `wordnet ${pos} filtering reasons do not add up`,
    );
    assert(stats.lines === stats.synset_records + stats.non_record_lines, `wordnet ${pos} line counts do not add up`);
  }

  const hownetBytes = readFileSync(join(ASSETS, manifest.hownet.asset));
  assert(manifest.hownet.asset === "hownet.zst", "unexpected hownet asset name");
  const hownetLines = parseAsset(hownetBytes, manifest.hownet, "hownet");
  const hownet = validateGroups(
    hownetLines,
    ["zh", "en"],
    { zh: "zh", en: "en" },
    manifest.baseline.hownet,
    "hownet",
  );
  assert(hownet.counts.zh.groups === manifest.baseline.hownet.zh_groups, "hownet zh groups in payload mismatch");
  assert(hownet.counts.zh.words === manifest.baseline.hownet.zh_words, "hownet zh words in payload mismatch");
  assert(hownet.counts.en.groups === manifest.baseline.hownet.en_groups, "hownet en groups in payload mismatch");
  assert(hownet.counts.en.words === manifest.baseline.hownet.en_words, "hownet en words in payload mismatch");
  validateSentinels(hownet.groups, manifest.hownet.sentinels, "hownet");

  const wordnetBytes = readFileSync(join(ASSETS, manifest.wordnet.asset));
  assert(manifest.wordnet.asset === "wordnet.zst", "unexpected wordnet asset name");
  const wordnetLines = parseAsset(wordnetBytes, manifest.wordnet, "wordnet");
  const wordnet = validateGroups(
    wordnetLines,
    ["noun", "verb", "adj", "adv"],
    { noun: "wn", verb: "wn", adj: "wn", adv: "wn" },
    manifest.baseline.wordnet,
    "wordnet",
  );
  for (const pos of ["noun", "verb", "adj", "adv"]) {
    assert(
      wordnet.counts[pos].groups === manifest.baseline.wordnet[pos].groups,
      `wordnet ${pos} groups in payload mismatch`,
    );
    assert(
      wordnet.counts[pos].words === manifest.baseline.wordnet[pos].words,
      `wordnet ${pos} words in payload mismatch`,
    );
  }
  const uniqueWordnet = new Set(Object.values(wordnet.uniqueWords).flatMap((set) => [...set]));
  assert(uniqueWordnet.size === manifest.baseline.wordnet.unique_words, "wordnet unique_words in payload mismatch");
  validateSentinels(wordnet.groups, manifest.wordnet.sentinels, "wordnet");

  for (const [entry, label] of [
    [manifest.hownet.source, "hownet"],
    [manifest.wordnet.source, "wordnet"],
  ]) {
    assert(entry.license && entry.license_file && entry.license_sha256, `${label} license metadata missing`);
    const licenseBytes = readFileSync(join(ASSETS, entry.license_file));
    assert(sha256(licenseBytes) === entry.license_sha256, `${label} license sha256 mismatch`);
  }

  const allowedTop = new Set(["hownet.zst", "wordnet.zst", "manifest.json", "licenses"]);
  for (const name of readdirSync(ASSETS)) {
    assert(allowedTop.has(name), `unexpected file in synonyms assets: ${name}`);
  }
  assert(statSync(join(ASSETS, "licenses")).isDirectory(), "licenses directory missing");
  for (const name of readdirSync(join(ASSETS, "licenses"))) {
    assert(
      name === "OpenHowNet-MIT.txt" || name === "WordNet-3.0-LICENSE.txt",
      `unexpected license file: ${name}`,
    );
  }

  console.log(
    `verify-kb-synonyms: ok hownet(zh=${hownet.counts.zh.groups}/${hownet.counts.zh.words}, ` +
      `en=${hownet.counts.en.groups}/${hownet.counts.en.words}) ` +
      `wordnet(${["noun", "verb", "adj", "adv"]
        .map((pos) => `${pos}=${wordnet.counts[pos].groups}/${wordnet.counts[pos].words}`)
        .join(", ")}) assets=${hownetBytes.length + wordnetBytes.length}B`,
  );
}

try {
  main();
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exit(1);
}
