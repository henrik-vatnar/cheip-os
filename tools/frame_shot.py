#!/usr/bin/env python3
"""Puts a 720x1280 screenshot into the Lumia frame used on the site.

usage: tools/frame_shot.py shot.png out-front-name.webp [shot2.png out2.webp ...]

The frame is site/img/r/out-front-lock.webp: its screen is the rectangle
x 116..583, y 242..1073 (468x832, 9:16), covered whole by the new picture.
"""
import sys
from pathlib import Path
from PIL import Image

FRAME = Path(__file__).resolve().parent.parent / "site/img/r/out-front-lock.webp"
X, Y, W, H = 116, 242, 468, 832


def frame(shot: str, out: str) -> None:
    base = Image.open(FRAME).convert("RGBA")
    pic = Image.open(shot).convert("RGBA").resize((W, H), Image.LANCZOS)
    base.paste(pic, (X, Y))
    base.save(out, "WEBP", quality=86, method=6)


if __name__ == "__main__":
    args = sys.argv[1:]
    if not args or len(args) % 2:
        sys.exit(__doc__)
    for i in range(0, len(args), 2):
        frame(args[i], args[i + 1])
        print(args[i + 1])
