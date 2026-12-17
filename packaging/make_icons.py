#!/usr/bin/env python3
"""Generate the OpenReel app icon (PNG, ICNS, ICO, Linux sizes) without external deps.

Design: a polished indigo→blue→cyan squircle with a soft highlight, a white
rounded film-screen and a play triangle cut out of it (negative space).
All shapes are rendered with supersampling for smooth edges.
"""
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


def clamp01(v: float) -> float:
    return 0.0 if v < 0.0 else 1.0 if v > 1.0 else v


def inside_rounded(x: float, y: float, half: float, r: float) -> bool:
    qx = abs(x) - half + r
    qy = abs(y) - half + r
    if qx > 0 and qy > 0:
        return qx * qx + qy * qy <= r * r
    return abs(x) <= half and abs(y) <= half


def rounded_distance(x: float, y: float, half: float, r: float) -> float:
    qx = abs(x) - half + r
    qy = abs(y) - half + r
    ox = max(qx, 0.0)
    oy = max(qy, 0.0)
    return (ox * ox + oy * oy) ** 0.5 + min(max(qx, qy), 0.0) - r


def inside_triangle(px: float, py: float, cx: float, cy: float) -> bool:
    ax, ay = cx - 0.128, cy - 0.196
    bx, by = cx - 0.128, cy + 0.196
    ccx, ccy = cx + 0.248, cy
    d1 = (px - bx) * (ay - by) - (ax - bx) * (py - by)
    d2 = (px - ccx) * (by - ccy) - (bx - ccx) * (py - ccy)
    d3 = (px - ax) * (ccy - ay) - (ccx - ax) * (py - ay)
    has_neg = d1 < 0 or d2 < 0 or d3 < 0
    has_pos = d1 > 0 or d2 > 0 or d3 > 0
    return not (has_neg and has_pos)


def lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def render(size: int) -> bytes:
    ss = 2
    n = size * ss
    out = bytearray(size * size * 4)
    inv = 1.0 / n
    # Squircle bounds (fills ~82% of the canvas like modern desktop icons)
    half = 0.80
    radius = 0.36
    # Glyph (screen) bounds
    screen_half_w = 0.52
    screen_half_h = 0.40
    screen_r = 0.125
    screen_cx = 0.008
    screen_cy = -0.008

    for oy in range(size):
        for ox in range(size):
            r_acc = g_acc = b_acc = a_acc = 0.0
            for sy in range(ss):
                for sx in range(ss):
                    x = ((ox * ss + sx + 0.5) * inv) * 2.0 - 1.0
                    y = ((oy * ss + sy + 0.5) * inv) * 2.0 - 1.0
                    if not inside_rounded(x, y, half, radius):
                        continue
                    # Diagonal gradient: indigo -> blue -> cyan
                    t = clamp01((x * 0.45 + y * 0.55 + 1.0) * 0.5)
                    if t < 0.5:
                        u = t * 2.0
                        cr = lerp(112, 52, u)
                        cg = lerp(72, 114, u)
                        cb = lerp(255, 255, u)
                    else:
                        u = (t - 0.5) * 2.0
                        cr = lerp(52, 6, u)
                        cg = lerp(114, 178, u)
                        cb = lerp(255, 224, u)
                    # Top-left soft glow
                    glow = clamp01(1.0 - (((x + 0.38) ** 2 + (y + 0.45) ** 2) / 0.85) ** 0.5)
                    glow = glow * glow * 0.10
                    cr = lerp(cr, 255, glow)
                    cg = lerp(cg, 255, glow)
                    cb = lerp(cb, 255, glow)
                    # Bottom-right depth vignette
                    vig = clamp01((x * 0.4 + y * 0.5 + 0.75) * 0.5)
                    depth = 1.0 - vig * 0.16
                    cr *= depth
                    cg *= depth
                    cb *= depth
                    # Subtle inner rim highlight near the squircle edge
                    dist = rounded_distance(x, y, half, radius)
                    if dist > -0.06:
                        rim = clamp01((dist + 0.06) / 0.06) * 0.16
                        cr = lerp(cr, 255, rim)
                        cg = lerp(cg, 255, rim)
                        cb = lerp(cb, 255, rim)
                    # Soft drop shadow under the glyph
                    sd = rounded_distance(
                        x - screen_cx,
                        y - screen_cy - 0.048,
                        screen_half_w + 0.010,
                        screen_r + 0.010,
                    )
                    if sd > 0.0 and sd < 0.12:
                        sh = (1.0 - sd / 0.12) ** 2 * 0.30
                        cr = lerp(cr, 12, sh)
                        cg = lerp(cg, 16, sh)
                        cb = lerp(cb, 43, sh)
                    # White rounded screen, with play triangle cut out
                    on_screen = inside_rounded(
                        x - screen_cx, y - screen_cy, screen_half_w, screen_r
                    )
                    if on_screen:
                        if inside_triangle(x, y, screen_cx + 0.020, screen_cy):
                            # Cutout: let the gradient show through (slightly darker)
                            cr *= 0.97
                            cg *= 0.97
                            cb *= 0.97
                        else:
                            shade = clamp01((y - screen_cy + screen_half_h) / (2 * screen_half_h))
                            cr = lerp(255, 236, shade * 0.55)
                            cg = lerp(255, 242, shade * 0.55)
                            cb = lerp(255, 255, shade * 0.2)
                    r_acc += cr
                    g_acc += cg
                    b_acc += cb
                    a_acc += 255.0
            k = ss * ss
            idx = (oy * size + ox) * 4
            out[idx] = int(r_acc / k + 0.5)
            out[idx + 1] = int(g_acc / k + 0.5)
            out[idx + 2] = int(b_acc / k + 0.5)
            out[idx + 3] = int(a_acc / k + 0.5)
    return bytes(out)


def main() -> None:
    master = ICONS / "1024x1024.png"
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
