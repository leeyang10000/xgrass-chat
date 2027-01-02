#!/usr/bin/env python3
"""Compile BSD-2-Clause cmusphinx/cmudict (`cmudict.dict`) into a compact
front-coded binary lexicon (`en_frontend/data/cmudict.bin.zlib`).

Binary format `ENLEX002` (little-endian):
  - magic:         8 bytes  b"ENLEX002"
  - word_count:    u32      number of sorted lowercase primary words
  - block_size:    u16      restart interval (default 32)
  - reserved:      u16      0
  - block_count:   u32      number of front-coded blocks
  - word_lens:     [u16; block_count] byte length of each block in `word_blob`
  - phone_lens:    [u16; block_count] byte length of each block in `phone_blob`
  - word_blob:     concatenated front-coded word blocks. Each entry:
      - prefix_len: u8 (always 0 for entry 0 of a block)
      - suffix_len: u8
      - suffix:     [u8; suffix_len] (ASCII lowercase)
  - phone_blob:    concatenated front-coded packed phone blocks. Each entry:
      - prefix_len: u8 (always 0 for entry 0 of a block)
      - suffix_len: u8
      - suffix:     [u8; suffix_len] (packed 1-byte phone IDs:
                      0..=23  -> 24 ARPAbet consonants
                      24..=68 -> 15 ARPAbet vowels * 3 stress levels (0,1,2))
"""

from __future__ import annotations

import argparse
import pathlib
import re
import struct
import zlib

CONSONANTS = [
    "B", "CH", "D", "DH", "F", "G", "HH", "JH", "K", "L", "M", "N",
    "NG", "P", "R", "S", "SH", "T", "TH", "V", "W", "Y", "Z", "ZH",
]
VOWELS = [
    "AA", "AE", "AH", "AO", "AW", "AY", "EH", "ER", "EY", "IH", "IY",
    "OW", "OY", "UH", "UW",
]

CONS_MAP = {c: idx for idx, c in enumerate(CONSONANTS)}
VOWEL_MAP = {v: idx for idx, v in enumerate(VOWELS)}
ALT_RE = re.compile(r"\(\d+\)$")


def pack_phone(token: str) -> int:
    if token in CONS_MAP:
        return CONS_MAP[token]
    if len(token) >= 2 and token[-1] in ("0", "1", "2"):
        base = token[:-1]
        stress = int(token[-1])
        if base in VOWEL_MAP:
            return 24 + VOWEL_MAP[base] * 3 + stress
    raise ValueError(f"Unsupported ARPAbet phone token: {token!r}")


def parse_cmudict(path: pathlib.Path) -> list[tuple[bytes, bytes]]:
    entries: dict[str, bytes] = {}
    with path.open("r", encoding="utf-8") as fh:
        for lineno, raw in enumerate(fh, 1):
            line = raw.split("#", 1)[0].strip()
            if not line:
                continue
            parts = line.split()
            if len(parts) < 2:
                continue
            word = parts[0]
            if ALT_RE.search(word):
                # Keep primary pronunciation in main table; homograph alternates
                # are handled explicitly in `src/homograph.rs`.
                continue
            word_lower = word.lower()
            if not word_lower.isascii():
                raise ValueError(f"Non-ASCII word at line {lineno}: {word!r}")
            packed = bytes(pack_phone(p) for p in parts[1:])
            if len(word_lower) > 255 or len(packed) > 255:
                raise ValueError(f"Entry exceeds u8 length at line {lineno}: {word!r}")
            entries.setdefault(word_lower, packed)
    return sorted(((k.encode("ascii"), v) for k, v in entries.items()), key=lambda kv: kv[0])


def common_prefix_len(a: bytes, b: bytes) -> int:
    limit = min(len(a), len(b), 255)
    i = 0
    while i < limit and a[i] == b[i]:
        i += 1
    return i


def encode_binary(entries: list[tuple[bytes, bytes]], block_size: int = 32) -> bytes:
    word_count = len(entries)
    word_lens: list[int] = []
    phone_lens: list[int] = []
    word_blob = bytearray()
    phone_blob = bytearray()

    for block_start in range(0, word_count, block_size):
        w_start = len(word_blob)
        p_start = len(phone_blob)
        prev_w = b""
        prev_p = b""
        for idx in range(block_start, min(block_start + block_size, word_count)):
            word, phones = entries[idx]
            w_pl = 0 if idx == block_start else common_prefix_len(prev_w, word)
            w_suf = word[w_pl:]
            word_blob.append(w_pl)
            word_blob.append(len(w_suf))
            word_blob.extend(w_suf)

            p_pl = 0 if idx == block_start else common_prefix_len(prev_p, phones)
            p_suf = phones[p_pl:]
            phone_blob.append(p_pl)
            phone_blob.append(len(p_suf))
            phone_blob.extend(p_suf)

            prev_w = word
            prev_p = phones

        w_len = len(word_blob) - w_start
        p_len = len(phone_blob) - p_start
        if w_len > 65535 or p_len > 65535:
            raise ValueError(f"Block at {block_start} exceeds u16 length: w={w_len}, p={p_len}")
        word_lens.append(w_len)
        phone_lens.append(p_len)

    block_count = len(word_lens)
    out = bytearray()
    out.extend(b"ENLEX002")
    out.extend(struct.pack("<IHHI", word_count, block_size, 0, block_count))
    out.extend(struct.pack(f"<{block_count}H", *word_lens))
    out.extend(struct.pack(f"<{block_count}H", *phone_lens))
    out.extend(word_blob)
    out.extend(phone_blob)
    return bytes(out)


def main() -> None:
    parser = argparse.ArgumentParser(description="Compile cmudict.dict to front-coded cmudict.bin.zlib")
    parser.add_argument("--input", required=True, type=pathlib.Path, help="Path to cmudict.dict")
    parser.add_argument("--out", required=True, type=pathlib.Path, help="Output path for cmudict.bin.zlib")
    parser.add_argument("--block-size", type=int, default=32, help="Front-coding restart block size")
    args = parser.parse_args()

    entries = parse_cmudict(args.input)
    raw = encode_binary(entries, block_size=args.block_size)
    compressed = zlib.compress(raw, level=9)

    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_bytes(compressed)
    print(
        f"Compiled {len(entries)} primary entries -> raw {len(raw):,} bytes, "
        f"zlib-9 {len(compressed):,} bytes ({len(compressed) / 1024:.1f} KiB) -> {args.out}"
    )


if __name__ == "__main__":
    main()
