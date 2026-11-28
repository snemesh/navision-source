#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""The H.264 fixtures of У3d (`src/h264/tests.rs`), made by ffmpeg's
libx264 with what openh264 is set to in У3b: Constrained Baseline, no
B-frames, one key frame at the start and none after, BT.601 limited range
written in the SPS's VUI (matrix 5, `video_full_range_flag` 0).

    python3 crates/nova-remote-app/testdata/make-h264.py

Each picture is made here from a formula the tests compute again (the
source is not stored), and goes to

    ffmpeg -f rawvideo -pix_fmt bgra -s WxH -r 30 -i - \
      -vf scale=out_color_matrix=bt601:out_range=tv \
      -c:v libx264 -profile:v baseline -pix_fmt yuv420p -bf 0 -g 1000 -keyint_min 1000 \
      -qp Q -threads 1 -colorspace bt470bg -color_primaries bt470bg -color_trc smpte170m \
      -color_range tv -x264-params scenecut=0:aud=0 -f h264 -

Its Annex B is cut as the server sends it (`Tile::H264`): a file is
records of a 4-byte big-endian length and bytes — the SPS, the PPS, then
each frame's slice NAL units in AVCC (a 4-byte length ahead of each). SEI
and AUD are left out.

To make again with the encoder of У3b (openh264 with `VuiConfig::bt601()`)
once it is in: the same pictures, the same records.
"""

import os
import struct
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))

# BGRA of the patches, left to right; the second frame has them reversed.
PATCHES = [(0, 0, 0), (255, 255, 255), (0, 0, 255), (0, 255, 0), (255, 0, 0)]


def patches(w, h, t):
    order = PATCHES if t == 0 else PATCHES[::-1]
    row = bytearray()
    for x in range(w):
        b, g, r = order[x * len(order) // w]
        row += bytes((b, g, r, 255))
    return bytes(row) * h


def tri(a):
    """A triangle wave of period 512, 0..255."""
    return min(abs(a % 512 - 256), 255)


def motion(w, h, t):
    out = bytearray()
    for y in range(h):
        for x in range(w):
            r = tri(4 * x + 32 * t)
            g = tri(4 * y + 16 * t)
            b = tri(2 * x + 2 * y - 24 * t)
            out += bytes((b, g, r, 255))
    return bytes(out)


def encode(w, h, frames, qp):
    cmd = [
        "ffmpeg", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", f"{w}x{h}", "-r", "30", "-i", "-",
        "-vf", "scale=out_color_matrix=bt601:out_range=tv",
        "-c:v", "libx264", "-profile:v", "baseline", "-pix_fmt", "yuv420p", "-bf", "0", "-g", "1000", "-keyint_min", "1000",
        "-qp", str(qp), "-threads", "1", "-colorspace", "bt470bg", "-color_primaries", "bt470bg", "-color_trc", "smpte170m",
        "-color_range", "tv", "-x264-params", "scenecut=0:aud=0", "-f", "h264", "-",
    ]
    return subprocess.run(cmd, input=b"".join(frames), stdout=subprocess.PIPE, check=True).stdout


def nals(annex_b):
    starts = []
    i = 0
    while i + 3 <= len(annex_b):
        if annex_b[i:i + 3] == b"\0\0\1":
            starts.append(i + 3)
            i += 3
        else:
            i += 1
    for n, s in enumerate(starts):
        end = starts[n + 1] - 3 if n + 1 < len(starts) else len(annex_b)
        while end > s and annex_b[end - 1] == 0:
            end -= 1
        yield annex_b[s:end]


def records(annex_b):
    sps = pps = None
    frames = []
    for nal in nals(annex_b):
        kind = nal[0] & 0x1F
        if kind == 7:
            sps = nal
        elif kind == 8:
            pps = nal
        elif kind in (1, 5):
            # x264 at one thread: one slice per frame.
            frames.append(struct.pack(">I", len(nal)) + nal)
    assert sps and pps and frames, "no SPS, PPS or frames"
    return b"".join(struct.pack(">I", len(r)) + r for r in [sps, pps] + frames), len(frames)


def make(name, w, h, count, picture, qp):
    data, n = records(encode(w, h, [picture(w, h, t) for t in range(count)], qp))
    assert n == count, f"{name}: {n} frames, not {count}"
    with open(os.path.join(HERE, name), "wb") as f:
        f.write(data)
    print(f"{name}: {n} frames, {len(data)} bytes")


if __name__ == "__main__":
    if subprocess.run(["ffmpeg", "-version"], stdout=subprocess.DEVNULL).returncode != 0:
        sys.exit("ffmpeg is needed")
    make("patches-640x360.h264s", 640, 360, 2, patches, 10)
    make("patches-1280x720.h264s", 1280, 720, 2, patches, 10)
    make("motion-320x180.h264s", 320, 180, 30, motion, 20)
