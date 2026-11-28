# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""The pixels of the PNGs a headless NovaOS writes (`nova-ctl screenshot`),
for the `check-*` scripts, without image libraries."""

import itertools
import struct
import zlib


class Png:
    """The rows of an RGBA PNG (NovaOS writes its PNGs with the Sub
    filter, so a row decodes on its own). `rows` decodes every filter
    (None, Sub, Up, Average, Paeth), for whole-frame comparisons."""

    def __init__(self, path):
        data = open(path, "rb").read()
        pos, idat = 8, []
        while pos < len(data):
            length = int.from_bytes(data[pos:pos + 4], "big")
            kind, body = data[pos + 4:pos + 8], data[pos + 8:pos + 8 + length]
            pos += 12 + length
            if kind == b"IHDR":
                self.w, self.h = int.from_bytes(body[:4], "big"), int.from_bytes(body[4:8], "big")
                depth, color = body[8], body[9]
                if depth != 8 or color not in (2, 6):
                    raise ValueError("PNG of depth %d, colour type %d: only 8-bit RGB and RGBA are decoded" % (depth, color))
                self.bpp = 4 if color == 6 else 3
            elif kind == b"IDAT":
                idat.append(body)
        self.raw = zlib.decompress(b"".join(idat))
        self.stride = self.w * self.bpp
        self._rows = None

    def rgba(self, x, y):
        if self._rows is not None:
            i = y * self.stride + x * self.bpp
            px = self._rows[i:i + self.bpp]
            return tuple(px) + ((255,) if self.bpp == 3 else ())
        start = y * (self.stride + 1)
        kind, line = self.raw[start], bytearray(self.raw[start + 1:start + 1 + self.stride])
        if kind == 1:
            for i in range(self.bpp, (x + 1) * self.bpp):
                line[i] = (line[i] + line[i - self.bpp]) & 0xFF
        elif kind != 0:
            raise ValueError("row filter %d: only None and Sub are decoded here; call rows() first" % kind)
        return tuple(line[x * self.bpp:x * self.bpp + self.bpp]) + ((255,) if self.bpp == 3 else ())

    def rows(self, first=0):
        """The unfiltered pixel bytes of rows `first`.. to the bottom, every
        filter decoded (the whole image once, then kept)."""
        if self._rows is None:
            self._rows = _unfilter(self.raw, self.h, self.stride, self.bpp)
        return self._rows[first * self.stride:]


def _unfilter(raw, h, stride, bpp):
    out = bytearray(h * stride)
    prev = bytes(stride)
    for y in range(h):
        start = y * (stride + 1)
        kind, line = raw[start], raw[start + 1:start + 1 + stride]
        if kind == 0:
            cur = bytes(line)
        elif kind == 1:
            cur = bytearray(stride)
            for c in range(bpp):
                cur[c::bpp] = bytes(v & 0xFF for v in itertools.accumulate(line[c::bpp]))
            cur = bytes(cur)
        elif kind == 2:
            cur = bytes((a + b) & 0xFF for a, b in zip(line, prev))
        elif kind == 3:
            cur = bytearray(line)
            for i in range(stride):
                left = cur[i - bpp] if i >= bpp else 0
                cur[i] = (cur[i] + ((left + prev[i]) >> 1)) & 0xFF
            cur = bytes(cur)
        elif kind == 4:
            cur = bytearray(line)
            for i in range(stride):
                a = cur[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pred = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                cur[i] = (cur[i] + pred) & 0xFF
            cur = bytes(cur)
        else:
            raise ValueError("row filter %d is not a PNG filter" % kind)
        out[y * stride:(y + 1) * stride] = cur
        prev = cur
    return bytes(out)


def write_png(path, w, h, rgba):
    """`rgba` (w*h*4 bytes, rows top to bottom) as an RGBA PNG, rows with the Sub filter."""
    stride = w * 4
    lines = []
    for y in range(h):
        row = rgba[y * stride:(y + 1) * stride]
        sub = bytearray(stride)
        sub[:4] = row[:4]
        for c in range(4):
            vals = row[c::4]
            sub[4 + c::4] = bytes((b - a) & 0xFF for a, b in zip(vals, vals[1:]))
        lines.append(b"\x01" + bytes(sub))

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)

    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n")
        f.write(chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)))
        f.write(chunk(b"IDAT", zlib.compress(b"".join(lines), 9)))
        f.write(chunk(b"IEND", b""))
