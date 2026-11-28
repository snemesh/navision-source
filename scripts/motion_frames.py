# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Frames of a motion caught in a burst, for the smoothness checks
(`docs/TEST-PLAN.md`, «Плавность»): how far a picture moved between two
screenshots.
"""


def row_profile(png, x0, x1, y0, y1, step=2):
    """The mean brightness of each row y0..y1 over columns x0..x1: the
    green channel of the decoded rows sliced at once (brightness to within
    a few %, enough to tell rows of text apart)."""
    rows, bpp, stride = png.rows(), png.bpp, png.stride
    x0, x1 = int(x0), int(x1)
    n = len(range(x0, x1, step))
    return [sum(rows[y * stride + x0 * bpp + 1:y * stride + x1 * bpp:bpp * step]) / n for y in range(int(y0), int(y1))]


def shift(before, after, most):
    """(s, error): the s in -most..most with after[i] ≈ before[i + s] at the
    least mean difference, over the part both cover. Content scrolled down
    moves up: s > 0."""
    best = (0, float("inf"))
    n = len(before)
    for s in range(-most, most + 1):
        lo, hi = max(0, -s), min(n, n - s)
        if hi - lo < n // 2:
            continue
        err = sum(abs(after[i] - before[i + s]) for i in range(lo, hi)) / (hi - lo)
        if err < best[1]:
            best = (s, err)
    return best
