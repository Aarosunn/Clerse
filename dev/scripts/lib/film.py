#!/usr/bin/env python3
"""film.py <out.png> <stop-file> [X Y W H]: films the sway it runs in until the file appears, 5 s at most, as an animated PNG."""
import os
import struct
import subprocess
import sys
import time
import zlib

SECONDS, HOLD, PAUSE = 5.0, 0.8, 0.06


def grab(geometry):
    ppm = subprocess.run(["grim", *(["-g", geometry] if geometry else []), "-t", "ppm", "-"], check=True, capture_output=True).stdout
    _, width, height, _, pixels = ppm.split(maxsplit=4) if ppm[:2] == b"P6" else (0, 0, 0, 0, b"")
    size = int(width) * int(height) * 3
    return int(width), int(height), ppm[-size:]


def changed(old, new, width, height):
    """(x, y, width, height) of what differs between two pictures, or None."""
    stride, rows, left, right = width * 3, [], width, 0
    for y in range(height):
        a, b = old[y * stride:(y + 1) * stride], new[y * stride:(y + 1) * stride]
        if a != b:
            rows.append(y)
            bits = int.from_bytes(a, "big") ^ int.from_bytes(b, "big")
            left = min(left, (stride - (bits.bit_length() + 7) // 8) // 3)
            right = max(right, (stride - 1 - ((bits & -bits).bit_length() - 1) // 8) // 3 + 1)
    return (left, rows[0], right - left, rows[-1] - rows[0] + 1) if rows else None


def chunk(name, data):
    return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))


def png(frames, width, height):
    """`frames` are (seconds shown, box, all pixels)."""
    parts, number = [b"\x89PNG\r\n\x1a\n", chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)), chunk(b"acTL", struct.pack(">II", len(frames), 0))], 0
    for index, (shown, (x, y, w, h), pixels) in enumerate(frames):
        parts.append(chunk(b"fcTL", struct.pack(">IIIIIHHBB", number, w, h, x, y, round(shown * 1000), 1000, 0, 0)))
        rows = b"".join(b"\0" + pixels[((y + r) * width + x) * 3:((y + r) * width + x + w) * 3] for r in range(h))
        body = zlib.compress(rows, 9)
        parts.append(chunk(b"fdAT", struct.pack(">I", number + 1) + body) if index else chunk(b"IDAT", body))
        number += 2 if index else 1
    return b"".join([*parts, chunk(b"IEND", b"")])


def main():
    out, stop, *part = sys.argv[1:]
    geometry = "{},{} {}x{}".format(*part) if part else ""
    began, shots = time.monotonic(), []
    while True:
        at = time.monotonic() - began
        shots.append((at, *grab(geometry)))
        if os.path.exists(stop) or at > SECONDS:
            break
        time.sleep(PAUSE)
    _, width, height, last = shots[0]
    kept = [(0.0, (0, 0, width, height), last)]
    for at, _, _, pixels in shots[1:]:
        box = changed(last, pixels, width, height)
        if box:
            kept.append((at, box, pixels))
            last = pixels
    ends = [at for at, _, _ in kept[1:]] + [min(shots[-1][0], SECONDS) + HOLD]
    data = png([(max(end - at, 0.02), box, pixels) for (at, box, pixels), end in zip(kept, ends)], width, height)
    with open(out, "wb") as file:
        file.write(data)
    print(f"{len(kept)} pictures of {width} x {height}, {ends[-1]:.1f} s, {len(data) // 1000} KB")


if __name__ == "__main__":
    main()
