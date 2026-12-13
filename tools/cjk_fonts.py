#!/usr/bin/env python3
"""Builds the Chinese and Japanese fonts of MyChess.

Lato and Cinzel have no Chinese or Japanese characters, so these languages
use Noto Sans SC (simplified Chinese) and Noto Sans JP (SIL Open Font
License, see assets/fonts/OFL-NotoSansCJK.txt). The full fonts weigh 4 to
8 MB each: they are reduced to the characters MyChess shows (every text of
src/translations.rs, plus Latin letters for names and moves), which keeps
each one around a few hundred KB.

Run it again after changing a Chinese or Japanese translation (a test,
`cjk_font_has_every_character`, fails until then):

    pip install fonttools
    python3 tools/cjk_fonts.py /path/to/noto-cjk/Sans/SubsetOTF

The source folder must hold SC/NotoSansSC-{Regular,Bold}.otf and
JP/NotoSansJP-{Regular,Bold}.otf from https://github.com/notofonts/noto-cjk.
"""

import re
import sys
from pathlib import Path

from fontTools import subset

ROOT = Path(__file__).resolve().parent.parent
FONTS = ROOT / "assets" / "fonts"


def rust_strings(text):
    """The string literals of a Rust file, unescaped."""
    out = []
    for m in re.finditer(r'"((?:\\.|[^"\\])*)"', text):
        out.append(m.group(1).replace('\\"', '"').replace("\\n", "\n").replace("\\\\", "\\"))
    return out


def characters():
    chars = set()
    # Every translation (the Latin columns cost nothing: their letters are
    # in the ranges below anyway).
    chars.update("".join(rust_strings((ROOT / "src" / "translations.rs").read_text())))
    # Language names, symbols and every other text of the interface.
    for p in (ROOT / "src").glob("*.rs"):
        for s in rust_strings(p.read_text()):
            chars.update(c for c in s if not c.isascii())
    # Names of players and openings: ASCII, Latin-1 and Latin Extended-A.
    chars.update(chr(c) for c in range(0x20, 0x7F))
    chars.update(chr(c) for c in range(0xA0, 0x180))
    chars.update("‘’“”–—…•·−×≈←→↑↓●○■□★☆✓✗‹›«»½¼¾°∞№")
    return sorted(c for c in chars if c >= " ")


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    src = Path(sys.argv[1])
    chars = characters()
    text = "".join(chars)
    for script in ("SC", "JP"):
        for weight in ("Regular", "Bold"):
            name = f"NotoSans{script}-{weight}.otf"
            options = subset.Options()
            options.layout_features = ["*"]
            options.name_IDs = ["*"]
            options.name_languages = ["*"]
            options.notdef_outline = True
            options.hinting = False
            options.desubroutinize = False
            font = subset.load_font(str(src / script / name), options)
            sub = subset.Subsetter(options)
            sub.populate(text=text)
            sub.subset(font)
            subset.save_font(font, str(FONTS / name), options)
            print(f"{name}: {(FONTS / name).stat().st_size // 1024} KB")
    # The list checked by the test `cjk_font_has_every_character`.
    (FONTS / "cjk-chars.txt").write_text(
        "".join(c for c in chars if not c.isascii()) + "\n", encoding="utf-8"
    )
    print(f"{len(chars)} characters")


if __name__ == "__main__":
    main()
