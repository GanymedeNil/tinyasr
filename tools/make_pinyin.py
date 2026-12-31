"""Rebuild the embedded Mandarin table with Python 3 and Unicode 17.0 Unihan.zip.

    curl -fLO https://www.unicode.org/Public/17.0.0/ucd/Unihan.zip
    python3 tools/make_pinyin.py Unihan.zip

The generated data is distributed under src/itn/UNICODE-LICENSE.txt.
"""
import hashlib
from pathlib import Path
import struct
import sys
import unicodedata
import zipfile

FIRST, END = 0x3400, 0xA000
SHA256 = "f7a48b2b545acfaa77b2d607ae28747404ce02baefee16396c5d2d7a8ef34b5e"


def syllable(raw):
    # Preserve ü, remove tones. Each bit encodes a single possible confusion.
    raw = unicodedata.normalize("NFD", raw).replace("u\u0308", "v")
    key = "".join(c for c in raw if "a" <= c <= "z")
    assert key, raw
    bits = 0
    if key.startswith(("zh", "ch", "sh")):
        key, bits = key[0] + key[2:], 0x200
    elif key.startswith("l"):
        key, bits = "n" + key[1:], 0x400
    if key.endswith(("ang", "eng", "ing")):
        key, bits = key[:-1], bits | 0x800
    if key.endswith("en"):
        key, bits = key[:-2] + "an", bits | 0x1000
    return key, bits


def read_data(path):
    if hashlib.sha256(path.read_bytes()).hexdigest() != SHA256:
        raise ValueError("Expected the Unicode 17.0.0 Unihan.zip archive")
    chars = [[] for _ in range(END - FIRST)]
    with zipfile.ZipFile(path) as z, z.open("Unihan_Readings.txt") as src:
        for line in src:
            if not line.startswith(b"U+"):
                continue
            cp, field, values = line.decode().strip().split("\t", 2)
            code = int(cp[2:], 16)
            if not FIRST <= code < END:
                continue
            if field not in ("kMandarin", "kTGHZ2013", "kXHC1983", "kHanyuPinlu"):
                continue
            for v in values.split():
                py = v.split(":")[-1].split("(")[0]
                chars[code - FIRST].append((field != "kMandarin", syllable(py)))
    return chars


def build(chars):
    keys = sorted({k for readings in chars for _, (k, _) in readings})
    assert len(keys) < 512
    ids = {k: i + 1 for i, k in enumerate(keys)}
    # Dense little-endian u16 per codepoint. High bit tags an offset into
    # the following shared lists of readings, each prefixed by its length.
    table, extra, offsets = [], [], {}
    for readings in chars:
        ordered = sorted(readings, key=lambda reading: reading[0])  # kMandarin first, in source order
        codes = tuple(dict.fromkeys(ids[key] | bits for _, (key, bits) in ordered))
        if len(codes) <= 1:
            table.append(codes[0] if codes else 0)
        else:
            if codes not in offsets:
                offsets[codes] = len(extra)
                extra.extend([len(codes), *codes])
            table.append(0x8000 | offsets[codes])
    assert len(extra) < 0x8000
    data = table + extra
    print(sum(bool(r) for r in chars), "characters,", len(data) * 2, "bytes")
    return struct.pack(f"<{len(data)}H", *data)


if __name__ == "__main__":
    dest = Path(__file__).resolve().parents[1] / "src/itn/pinyin.bin"
    dest.write_bytes(build(read_data(Path(sys.argv[1]))))
