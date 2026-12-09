#!/usr/bin/env python3
"""Generates the MyChess app icon (original artwork) for every platform.

    python3 tools/icon.py

Writes assets/icon/icon.svg (rounded tile: macOS, Windows, Linux, window)
and assets/icon/icon-square.svg (full bleed: iOS and Android, which mask the
corners themselves), then rasterises them with examples/render_icon.rs
(resvg) and packs the platform files with Pillow:
  assets/icon/icon.icns          macOS bundle icon
  assets/icon/icon.ico           Windows .exe icon (embedded by build.rs)
  assets/icon/png/icon-N.png     Linux and window icons
  ios/AppIcon*.png               iOS home screen icons
  android/res/mipmap-*/ic_launcher.png
"""
import os
import subprocess
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "icon"

KING = """
  <g filter="url(#shadow)">
    <g fill="url(#brass)" stroke="#5a3a12" stroke-width="10" stroke-linejoin="round">
      <path d="M492 150 h40 v42 h42 v40 h-42 v58 h-40 v-58 h-42 v-40 h42 Z"/>
      <ellipse cx="512" cy="330" rx="50" ry="42"/>
      <path d="M318 430 C 290 350 420 322 512 380 C 604 322 734 350 706 430
               L 640 640 L 384 640 Z"/>
      <rect x="356" y="636" width="312" height="56" rx="20"/>
      <path d="M394 692 L 630 692 C 638 762 666 800 702 822 L 322 822
               C 358 800 386 762 394 692 Z"/>
      <rect x="276" y="818" width="472" height="66" rx="26"/>
    </g>
    <!-- engraved details -->
    <g fill="none" stroke="#7a5218" stroke-width="8" stroke-linecap="round" opacity="0.75">
      <path d="M512 392 L 512 600"/>
      <path d="M420 470 C 450 520 470 560 476 600"/>
      <path d="M604 470 C 574 520 554 560 548 600"/>
    </g>
    <g fill="none" stroke="#fff4cf" stroke-width="7" stroke-linecap="round" opacity="0.55">
      <path d="M352 410 C 360 380 410 368 470 390"/>
      <path d="M376 652 L 520 652"/>
      <path d="M298 834 L 470 834"/>
    </g>
  </g>
"""

DEFS = """
  <defs>
    <radialGradient id="wood" cx="50%" cy="38%" r="75%">
      <stop offset="0" stop-color="#5b3820"/>
      <stop offset="0.6" stop-color="#2f1d11"/>
      <stop offset="1" stop-color="#170e08"/>
    </radialGradient>
    <linearGradient id="brass" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#ffe9a8"/>
      <stop offset="0.45" stop-color="#d9a945"/>
      <stop offset="1" stop-color="#8f611f"/>
    </linearGradient>
    <linearGradient id="rim" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#e8c573"/>
      <stop offset="1" stop-color="#7d5420"/>
    </linearGradient>
    <pattern id="checks" width="256" height="256" patternUnits="userSpaceOnUse">
      <rect width="128" height="128" fill="#ffe7b8"/>
      <rect x="128" y="128" width="128" height="128" fill="#ffe7b8"/>
    </pattern>
    <filter id="shadow" x="-20%" y="-20%" width="140%" height="140%">
      <feDropShadow dx="0" dy="18" stdDeviation="18" flood-color="#000" flood-opacity="0.55"/>
    </filter>
    <filter id="tile" x="-10%" y="-10%" width="120%" height="125%">
      <feDropShadow dx="0" dy="14" stdDeviation="14" flood-color="#000" flood-opacity="0.35"/>
    </filter>
  </defs>
"""


def svg(rounded: bool) -> str:
    if rounded:
        # Apple-style tile: 824/1024 with a 185 corner radius.
        x, w, r = 100, 824, 185
        body = f"""
  <g filter="url(#tile)">
    <rect x="{x}" y="{x}" width="{w}" height="{w}" rx="{r}" fill="url(#wood)"/>
  </g>
  <clipPath id="clip"><rect x="{x}" y="{x}" width="{w}" height="{w}" rx="{r}"/></clipPath>
  <g clip-path="url(#clip)">
    <rect x="{x}" y="{x}" width="{w}" height="{w}" fill="url(#checks)" opacity="0.06"/>
  </g>
  <rect x="{x + 14}" y="{x + 14}" width="{w - 28}" height="{w - 28}" rx="{r - 14}"
        fill="none" stroke="url(#rim)" stroke-width="8" opacity="0.8"/>
  <g transform="translate(512 512) scale(0.72) translate(-512 -517)">{KING}</g>
"""
    else:
        body = f"""
  <rect width="1024" height="1024" fill="url(#wood)"/>
  <rect width="1024" height="1024" fill="url(#checks)" opacity="0.06"/>
  <g transform="translate(512 512) scale(0.78) translate(-512 -517)">{KING}</g>
"""
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024">'
        + DEFS
        + body
        + "</svg>\n"
    )


def render(svg_path: Path, size: int) -> Image.Image:
    raw = OUT / f".tmp-{size}.rgba"
    subprocess.run(
        [
            "cargo", "run", "--quiet", "--release", "--example", "render_icon", "--",
            str(svg_path), str(size), str(raw),
        ],
        cwd=ROOT,
        check=True,
    )
    img = Image.frombytes("RGBA", (size, size), raw.read_bytes())
    raw.unlink()
    return img


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    rounded = OUT / "icon.svg"
    square = OUT / "icon-square.svg"
    rounded.write_text(svg(True))
    square.write_text(svg(False))

    big = render(rounded, 1024)
    big_sq = render(square, 1024)

    def at(img: Image.Image, n: int) -> Image.Image:
        return img.resize((n, n), Image.LANCZOS)

    png = OUT / "png"
    png.mkdir(exist_ok=True)
    for n in (16, 32, 48, 64, 128, 256, 512):
        at(big, n).save(png / f"icon-{n}.png")
    big.save(OUT / "icon-1024.png")
    big.save(OUT / "icon.icns", sizes=[(16, 16), (32, 32), (64, 64), (128, 128), (256, 256), (512, 512), (1024, 1024)])
    big.save(OUT / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])

    # iOS: no transparency allowed.
    ios = ROOT / "ios"
    opaque = big_sq.convert("RGB")
    for name, n in {
        "AppIcon60x60@2x.png": 120,
        "AppIcon60x60@3x.png": 180,
        "AppIcon76x76@2x~ipad.png": 152,
        "AppIcon83.5x83.5@2x~ipad.png": 167,
    }.items():
        at(opaque, n).save(ios / name)

    # Android legacy launcher icons (rounded tile keeps a margin, like the
    # platform's own icons).
    for dens, n in {"mdpi": 48, "hdpi": 72, "xhdpi": 96, "xxhdpi": 144, "xxxhdpi": 192}.items():
        d = ROOT / "android" / "res" / f"mipmap-{dens}"
        d.mkdir(parents=True, exist_ok=True)
        at(big, n).save(d / "ic_launcher.png")
    print("icons written")


if __name__ == "__main__":
    sys.exit(main())
