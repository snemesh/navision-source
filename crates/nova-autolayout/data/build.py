#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Builds the lexicons of nova-autolayout from word frequency lists.

    python3 -I build.py LANG FREQ_LIST > /dev/null

FREQ_LIST is a «word count» list per line, most frequent first — the 50k
lists of github.com/hermitdave/FrequencyWords (content/2018/{en,ru,uk},
MIT, from OpenSubtitles). Writes next to this script:

  LANG.words  the WORDS most frequent words of the alphabet and the words
              of LANG.extra (if there is one, at least as common as
              EXTRA_ZIPF), sorted by
              bytes, one per line as «word<TAB>zipf×10» (zipf: log10 of the
              frequency per billion words), for a binary search in place.
  LANG.tri    character trigram costs: (A+1)^3 bytes, A letters and the
              word edge 0; the cost of the third letter after the first two
              in eighths of a bit, interpolated with bigram and unigram
              costs (Witten-Bell weights), from words weighted by log count.
"""
import math, os, sys

ALPHABETS = {
    "en": "abcdefghijklmnopqrstuvwxyz'",
    "ru": "абвгдеёжзийклмнопрстуфхцчшщъыьэюя",
    "uk": "абвгґдеєжзиіїйклмнопрстуфхцчшщьюя'",
}
WORDS = 50000
# Zipf ×10 of a word of LANG.extra: as common as an everyday word.
EXTRA_ZIPF = 40
# Short words of a subtitle corpus are often noise («lf» is «да» typed in
# the wrong layout); they stay, and the judge weighs them by frequency.
SHORT_RANK = {}


def main():
    lang, path = sys.argv[1], sys.argv[2]
    alphabet = ALPHABETS[lang]
    rows = []
    for line in open(path, encoding="utf-8"):
        parts = line.split()
        if len(parts) != 2:
            continue
        word, count = parts[0].lower(), int(parts[1])
        if not word or any(c not in alphabet for c in word) or word[0] == "'" or word[-1] == "'":
            continue
        rows.append((word, count))
    seen, kept = set(), []
    for rank, (word, count) in enumerate(rows):
        if word in seen or rank >= SHORT_RANK.get(len(word), WORDS):
            continue
        seen.add(word)
        kept.append((word, count))
        if len(kept) >= WORDS:
            break
    total = sum(c for _, c in rows)
    here = os.path.dirname(os.path.abspath(__file__))
    lines = {word: max(0, min(99, round(math.log10(count / total * 1e9) * 10))) for word, count in kept}
    extra = os.path.join(here, f"{lang}.extra")
    if os.path.exists(extra):
        for line in open(extra, encoding="utf-8"):
            if line.startswith("#"):
                continue
            for word in line.split():
                if any(c not in alphabet for c in word):
                    raise SystemExit(f"{extra}: {word} is not of the alphabet")
                lines[word] = max(lines.get(word, 0), EXTRA_ZIPF)
    with open(os.path.join(here, f"{lang}.words"), "w", encoding="utf-8") as f:
        for word in sorted(lines, key=str.encode):
            f.write(f"{word}\t{lines[word]}\n")
    with open(os.path.join(here, f"{lang}.tri"), "wb") as f:
        f.write(trigrams(kept, alphabet))


def trigrams(words, alphabet):
    n = len(alphabet) + 1
    idx = {c: i + 1 for i, c in enumerate(alphabet)}
    tri, bi, uni = {}, {}, [0.0] * n
    for word, count in words:
        w = 1.0 + math.log(count)
        seq = [0, 0] + [idx[c] for c in word] + [0]
        for a, b, c in zip(seq, seq[1:], seq[2:]):
            tri[(a, b, c)] = tri.get((a, b, c), 0.0) + w
            bi[(b, c)] = bi.get((b, c), 0.0) + w
            uni[c] += w
    ctx2, types2, ctx1, types1 = {}, {}, [0.0] * n, [0] * n
    for (a, b, c), w in tri.items():
        ctx2[(a, b)] = ctx2.get((a, b), 0.0) + w
        types2[(a, b)] = types2.get((a, b), 0) + 1
    for (b, c), w in bi.items():
        ctx1[b] += w
        types1[b] += 1
    total = sum(uni)
    out = bytearray(n * n * n)
    for a in range(n):
        for b in range(n):
            for c in range(n):
                p = (uni[c] + 0.5) / (total + 0.5 * n)
                if ctx1[b]:
                    l1 = ctx1[b] / (ctx1[b] + types1[b])
                    p = l1 * bi.get((b, c), 0.0) / ctx1[b] + (1 - l1) * p
                if ctx2.get((a, b)):
                    l2 = ctx2[(a, b)] / (ctx2[(a, b)] + types2[(a, b)])
                    p = l2 * tri.get((a, b, c), 0.0) / ctx2[(a, b)] + (1 - l2) * p
                out[(a * n + b) * n + c] = min(255, round(-math.log2(p) * 8))
    return bytes(out)


if __name__ == "__main__":
    main()
