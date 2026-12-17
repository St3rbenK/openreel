#!/usr/bin/env python3
"""Generate the OpenReel app icon (PNG, ICNS, ICO) without external deps."""
import math
import struct
import subprocess
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ICONS = ROOT / "packaging" / "icons"
ICONS.mkdir(parents=True, exist_ok=True)


def write_png(path: Path, width: int, height: int, rgba: bytes) -> None:
    def chunk(tag: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    raw = bytearray()
    stride = width * 4
    for y in range(height):
        raw.append(0)
        raw.extend(rgba[y * stride : (y + 1) * stride])
    data = zlib.compress(bytes(raw), 9)
    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", data)
    png += chunk(b"IEND", b"")
    path.write_bytes(png)


def inside_rounded(x: float, y: float, half: float, r: float) -> bool:
    qx = abs(x) - half + r
    qy = abs(y) - half + r
    return (
        max(qx, 0.0) ** 2 + max(qy, 0.0) ** 2 <= r * r
        if (qx > 0 and qy > 0)
        else (abs(x) <= half and abs(y) <= half)
    )


def inside_triangle(px: float, py: float) -> bool:
    # (x,y) points: A(-0.16,-0.24) B(-0.16,0.24) C(0.28,0)
    ax, ay = -0.16, -0.24
    bx, by = -0.16, 0.24
    cx, cy = 0.28, 0.0
    d1 = (px - bx) * (ay - by) - (ax - bx) * (py - by)
    d2 = (px - cx) * (by - cy) - (bx - cx) * (py - cy)
    d3 = (px - ax) * (cy - ay) - (cx - ax) * (py - ay)
    has_neg = d1 < 0 or d2 < 0 or d3 < 0
    has_pos = d1 > 0 or d2 > 0 or d3 > 0
    return not (has_neg and has_pos)


def render(size: int) -> bytes:
    ss = 2
    n = size * ss
    out = bytearray(size * size * 4)
    half = 0.46
    radius = 0.22
    inv = 1.0 / n
    for oy in range(size):
        for ox in range(size):
            r = g = b = a = 0.0
            for sy in range(ss):
                for sx in range(ss):
                    x = ((ox * ss + sx + 0.5) * inv) * 2.0 - 1.0
                    y = ((oy * ss + sy + 0.5) * inv) * 2.0 - 1.0
                    if not inside_rounded(x, y, half, radius):
                        continue
                    t = (x + 1.0) * 0.5 * 0.55 + (y + 1.0) * 0.5 * 0.45
                    cr = 99 + (59 - 99) * t
                    cg = 102 + (130 - 102) * t
                    cb = 241 + (246 - 241) * t
                    # Subtle inner dark disc
                    d = math.sqrt(x * x + y * y)
                    if d < 0.34:
                        cr = cr * 0.72 + 9 * 0.28
                        cg = cg * 0.72 + 9 * 0.28
                        cb = cb * 0.72 + 11 * 0.28
                    if inside_triangle(x, y):
                        cr, cg, cb = 255.0, 255.0, 255.0
                    r += cr
                    g += cg
                    b += cb
                    a += 255.0
            k = ss * ss
            idx = (oy * size + ox) * 4
            out[idx] = int(r / k + 0.5)
            out[idx + 1] = int(g / k + 0.5)
            out[idx + 2] = int(b / k + 0.5)
            out[idx + 3] = int(a / k + 0.5)
    return bytes(out)


def main() -> None:
    master = ICONS / "1024x1024.png"
    if not master.exists():
        print("Rendering 1024x1024 icon…")
        write_png(master, 1024, 1024, render(1024))

    sizes = [512, 256, 128, 64, 48, 32, 24, 16]
    for s in sizes:
        dest = ICONS / f"{s}x{s}.png"
        subprocess.run(
            ["sips", "-z", str(s), str(s), str(master), "--out", str(dest)],
            check=True,
            stdout=subprocess.DEVNULL,
        )

    # macOS .icns
    app = ROOT / "packaging" / "macos" / "OpenReel.app"
    (app / "Contents" / "MacOS").mkdir(parents=True, exist_ok=True)
    (app / "Contents" / "Resources").mkdir(parents=True, exist_ok=True)
    iconset = ROOT / "packaging" / "macos" / "OpenReel.iconset"
    iconset.mkdir(parents=True, exist_ok=True)
    mapping = {
        "icon_16x16.png": 16,
        "icon_16x16@2x.png": 32,
        "icon_32x32.png": 32,
        "icon_32x32@2x.png": 64,
        "icon_128x128.png": 128,
        "icon_128x128@2x.png": 256,
        "icon_256x256.png": 256,
        "icon_256x256@2x.png": 512,
        "icon_512x512.png": 512,
        "icon_512x512@2x.png": 1024,
    }
    for name, s in mapping.items():
        subprocess.run(
            ["sips", "-z", str(s), str(s), str(master), "--out", str(iconset / name)],
            check=True,
            stdout=subprocess.DEVNULL,
        )
    subprocess.run(
        ["iconutil", "-c", "icns", str(iconset), "-o", str(ICONS / "icon.icns")],
        check=True,
    )
    subprocess.run(
        ["cp", str(ICONS / "icon.icns"), str(app / "Contents" / "Resources" / "icon.icns")],
        check=True,
    )

    # Windows .ico (PNG-compressed entries)
    ico_sizes = [16, 24, 32, 48, 64, 128, 256]
    images = [(ICONS / f"{s}x{s}.png").read_bytes() for s in ico_sizes]
    header = struct.pack("<HHH", 0, 1, len(ico_sizes))
    offset = 6 + 16 * len(ico_sizes)
    directory = bytearray()
    for s, data in zip(ico_sizes, images):
        directory.extend(
            struct.pack(
                "<BBBBHHII",
                0 if s == 256 else s,
                0 if s == 256 else s,
                0,
                0,
                1,
                32,
                len(data),
                offset,
            )
        )
        offset += len(data)
    ico = header + bytes(directory) + b"".join(images)
    (ICONS / "icon.ico").write_bytes(ico)
    print("Icons written to", ICONS)


if __name__ == "__main__":
    main()
