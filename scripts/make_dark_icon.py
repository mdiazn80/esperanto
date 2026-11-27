"""Derives the dark-mode app icon from the light one.

Usage: python scripts/make_dark_icon.py icon/icon.png icon/icon-dark.png  (needs Pillow)
"""
import sys
from PIL import Image
src, dst = sys.argv[1], sys.argv[2]
im = Image.open(src).convert("RGBA")
px = im.load()
BG = (28, 28, 30)        # dark tile
FG = (242, 242, 242)     # bars that were black
Y = (255, 208, 0)        # brand yellow
for y in range(im.height):
    for x in range(im.width):
        r, g, b, a = px[x, y]
        if a == 0:
            continue
        if r - b > 60 and g - b > 40:            # yellow (or yellow blended with white)
            k = max(0.0, min(1.0, (255 - b) / (255 - Y[2])))
            out = tuple(round(k * Y[i] + (1 - k) * BG[i]) for i in range(3))
        else:                                     # grayscale: invert the luminance
            v = (r + g + b) / 3
            t = max(0.0, min(1.0, (255 - v) / (255 - 20)))
            out = tuple(round(BG[i] + t * (FG[i] - BG[i])) for i in range(3))
        px[x, y] = (*out, a)
im.save(dst)
