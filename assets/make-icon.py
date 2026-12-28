#!/usr/bin/env python3
"""Builds the app icon, the k of the Kelvin wordmark, ink on a porcelain tile: assets/icon.svg,
assets/Kelvin.ico, assets/Kelvin.res (the same images as a resource for the Windows linker) and,
on macOS, assets/Kelvin.icns.

Run from the repository root: python3 assets/make-icon.py
Needs Pillow and numpy, and iconutil for the .icns. The k comes from the traced wordmark in
crates/app/src/project_manager/wordmark.rs, so the icon follows the wordmark.
"""
import io
import math
import re
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
WORDMARK = ROOT / "crates/app/src/project_manager/wordmark.rs"
CANVAS = 1024
TILE = 824
SUPER = 4
EXPONENT = 5.0
GLYPH_WIDTH = 0.58
GLYPH_SHIFT = (-0.012, 0.004)
K_RIGHT_EDGE = 240.0
SHADOW = dict(rise=12, blur=14, alpha=0.26, colour=(40, 32, 22))
RIM_ALPHA = 0.12
WINDOWS_SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)
RT_ICON, RT_GROUP_ICON = 3, 14


def oklch(l, c, h):
    a, b = c * math.cos(math.radians(h)), c * math.sin(math.radians(h))
    l_ = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3
    m_ = (l - 0.1055613458 * a - 0.0638541728 * b) ** 3
    s_ = (l - 0.0894841775 * a - 1.2914855480 * b) ** 3
    linear = (
        4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_,
        -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_,
        -0.0041960863 * l_ - 0.7034186147 * m_ + 1.7076147010 * s_,
    )
    encode = lambda v: 12.92 * v if v <= 0.0031308 else 1.055 * max(v, 0.0) ** (1 / 2.4) - 0.055
    return tuple(round(255 * min(1.0, max(0.0, encode(v)))) for v in linear)


TOP = oklch(0.998, 0.001, 85)
BOTTOM = oklch(0.948, 0.006, 85)
INK = oklch(0.2, 0.006, 85)


def k_subpaths():
    d = re.search(r'd="([^"]+)"', WORDMARK.read_text()).group(1)
    parts = [part.strip() for part in re.split(r"(?=M)", d) if part.strip()]
    return [part for part in parts if max(float(v) for v in re.findall(r"-?\d+\.?\d*", part)[0::2]) < K_RIGHT_EDGE]


def flatten(subpath):
    tokens = re.findall(r"[MCLZ]|-?\d+\.?\d*", subpath)
    points, at, command, i = [], None, None, 0
    while i < len(tokens):
        if tokens[i] in "MCLZ":
            command = tokens[i]
            i += 1
        elif command in "ML":
            at = (float(tokens[i]), float(tokens[i + 1]))
            points.append(at)
            command, i = "L", i + 2
        elif command == "C":
            x1, y1, x2, y2, x3, y3 = (float(v) for v in tokens[i : i + 6])
            for step in range(1, 17):
                u = step / 16
                w = ((1 - u) ** 3, 3 * (1 - u) ** 2 * u, 3 * (1 - u) * u * u, u**3)
                points.append((w[0] * at[0] + w[1] * x1 + w[2] * x2 + w[3] * x3, w[0] * at[1] + w[1] * y1 + w[2] * y2 + w[3] * y3))
            at, i = (x3, y3), i + 6
        else:
            i += 1
    return points


def squircle(size, steps=720):
    r = size / 2
    signed = lambda v: math.copysign(abs(v) ** (2 / EXPONENT), v)
    return [(r * signed(math.cos(t)), r * signed(math.sin(t))) for t in (2 * math.pi * k / steps for k in range(steps))]


def placement(subpaths):
    numbers = [[float(v) for v in re.findall(r"-?\d+\.?\d*", part)] for part in subpaths]
    xs = [x for part in numbers for x in part[0::2]]
    ys = [y for part in numbers for y in part[1::2]]
    scale = TILE * GLYPH_WIDTH / (max(xs) - min(xs))
    dx = CANVAS / 2 - (min(xs) + max(xs)) / 2 * scale + TILE * GLYPH_SHIFT[0]
    dy = CANVAS / 2 - (min(ys) + max(ys)) / 2 * scale + TILE * GLYPH_SHIFT[1]
    return scale, dx, dy


def raster(subpaths, shadow_alpha=SHADOW["alpha"]):
    side = CANVAS * SUPER
    mid = side / 2
    mask = lambda points: (lambda m: (ImageDraw.Draw(m).polygon(points, fill=255), m)[1])(Image.new("L", (side, side), 0))
    tile = mask([(mid + x * SUPER, mid + y * SUPER) for x, y in squircle(TILE)])
    inner = mask([(mid + x * SUPER, mid + y * SUPER) for x, y in squircle(TILE - 3)])
    out = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    shadow = Image.new("L", (side, side), 0)
    shadow.paste(tile, (0, SHADOW["rise"] * SUPER))
    shadow = shadow.filter(ImageFilter.GaussianBlur(SHADOW["blur"] * SUPER)).point(lambda v: int(v * shadow_alpha))
    out = Image.composite(Image.new("RGBA", (side, side), SHADOW["colour"] + (255,)), out, shadow)
    edge = (side - TILE * SUPER) / 2 / side
    t = np.clip((np.linspace(0, 1, side)[:, None] - edge) / (1 - 2 * edge), 0, 1) ** 1.15
    face = np.zeros((side, side, 4), np.uint8)
    for channel in range(3):
        face[:, :, channel] = (TOP[channel] + (BOTTOM[channel] - TOP[channel]) * t).astype(np.uint8)
    face[:, :, 3] = 255
    out.paste(Image.fromarray(face, "RGBA"), (0, 0), tile)
    rim = Image.fromarray(np.clip(np.asarray(tile).astype(int) - np.asarray(inner).astype(int), 0, 255).astype(np.uint8))
    out.paste(Image.new("RGBA", (side, side), INK + (255,)), (0, 0), rim.point(lambda v: int(v * RIM_ALPHA)))
    scale, dx, dy = placement(subpaths)
    draw = ImageDraw.Draw(out)
    for part in subpaths:
        draw.polygon([((dx + x * scale) * SUPER, (dy + y * scale) * SUPER) for x, y in flatten(part)], fill=INK + (255,))
    return out.resize((CANVAS, CANVAS), Image.LANCZOS)


def svg(subpaths):
    hexed = lambda rgb: "#%02x%02x%02x" % rgb
    mid = CANVAS / 2
    outline = "M" + "L".join(f"{mid + x:.1f} {mid + y:.1f}" for x, y in squircle(TILE, 240)) + "Z"
    scale, dx, dy = placement(subpaths)
    glyph = " ".join(subpaths)
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {CANVAS} {CANVAS}">
  <defs>
    <linearGradient id="face" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="{hexed(TOP)}"/>
      <stop offset="1" stop-color="{hexed(BOTTOM)}"/>
    </linearGradient>
    <filter id="lift" x="-10%" y="-10%" width="120%" height="125%">
      <feDropShadow dx="0" dy="{SHADOW['rise']}" stdDeviation="{SHADOW['blur']}" flood-color="{hexed(SHADOW['colour'])}" flood-opacity="{SHADOW['alpha']}"/>
    </filter>
  </defs>
  <path d="{outline}" fill="url(#face)" stroke="{hexed(INK)}" stroke-opacity="{RIM_ALPHA}" stroke-width="1.5" filter="url(#lift)"/>
  <path d="{glyph}" fill="{hexed(INK)}" transform="translate({dx:.2f} {dy:.2f}) scale({scale:.4f})"/>
</svg>
"""


def windows_image(tile, size):
    single = io.BytesIO()
    png = size > 128
    tile.resize((size, size), Image.LANCZOS).save(single, "ICO", sizes=[(size, size)], bitmap_format="png" if png else "bmp")
    mask = b"" if png else bytes((size + 31) // 32 * 4 * size)  # Pillow leaves out the mask that the ICO format requires
    return single.getvalue()[22:] + mask


def resource(kind, name, flags, data):
    header = struct.pack("<IIHHHHIHHII", len(data), 32, 0xFFFF, kind, 0xFFFF, name, 0, flags, 0x409 if kind else 0, 0, 0)
    return header + data + b"\0" * (-len(data) % 4)


def windows_icon(tile):
    images = [windows_image(tile, size) for size in WINDOWS_SIZES]
    count = struct.pack("<HHH", 0, 1, len(images))
    ico = group = count
    offset = len(count) + 16 * len(images)
    for name, (size, image) in enumerate(zip(WINDOWS_SIZES, images), 1):
        entry = struct.pack("<BBBBHHI", size % 256, size % 256, 0, 0, 1, 32, len(image))
        ico += entry + struct.pack("<I", offset)
        group += entry + struct.pack("<H", name)
        offset += len(image)
    res = resource(0, 0, 0, b"") + b"".join(resource(RT_ICON, name, 0x1010, image) for name, image in enumerate(images, 1))
    return ico + b"".join(images), res + resource(RT_GROUP_ICON, 1, 0x1030, group)


def main():
    subpaths = k_subpaths()
    (ROOT / "assets/icon.svg").write_text(svg(subpaths), newline="\n")
    edge = (CANVAS - TILE) // 2
    ico, res = windows_icon(raster(subpaths, 0).crop((edge, edge, CANVAS - edge, CANVAS - edge)))
    (ROOT / "assets/Kelvin.ico").write_bytes(ico)
    (ROOT / "assets/Kelvin.res").write_bytes(res)
    if sys.platform != "darwin":
        return
    master = raster(subpaths)
    with tempfile.TemporaryDirectory() as scratch:
        iconset = Path(scratch) / "Kelvin.iconset"
        iconset.mkdir()
        for points in (16, 32, 128, 256, 512):
            master.resize((points, points), Image.LANCZOS).save(iconset / f"icon_{points}x{points}.png")
            master.resize((points * 2, points * 2), Image.LANCZOS).save(iconset / f"icon_{points}x{points}@2x.png")
        subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(ROOT / "assets/Kelvin.icns")], check=True)


if __name__ == "__main__":
    main()
