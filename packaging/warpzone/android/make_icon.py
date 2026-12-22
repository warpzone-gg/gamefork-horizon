#!/usr/bin/env python3
# Warpzone fork: draws the Android launcher icon: the block, all white, with
# fine lines for its edges and the grass rim, on Minecraft green. Lines are cut out of the white
# (transparent), so the adaptive icon's background shows through and the monochrome (themed)
# icon keeps them too. Writes res/mipmap-*/ic_launcher{,_foreground}.png.
#   python3 packaging/warpzone/android/make_icon.py [preview.png]
import math
import sys
from pathlib import Path

from PIL import Image, ImageDraw

GREEN = (0x5D, 0x9C, 0x3F, 255)  # res/values/colors.xml icon_background
SS = 8  # supersampling
RES = Path(__file__).resolve().parent / "res"
DENSITIES = {"mdpi": 1, "hdpi": 1.5, "xhdpi": 2, "xxhdpi": 3, "xxxhdpi": 4}

# Geometry in dp on the 108 dp adaptive canvas; the safe zone is a 66 dp circle.
C = 54.0
S = 29.0  # hexagon radius: every corner of the isometric cube sits on this circle
LINE = 1.5  # dp, the fine lines
# Grass rim on each side face: the edge of the grass, in 1/16 of the face, per texel column
# (outer edge → front corner), stepped like a pixel block.
RIM = [4, 4, 6, 4, 5, 4, 4, 6]


def foreground(px: int) -> Image.Image:
    k = px * SS / 108.0
    W = round(px * SS)
    img = Image.new("RGBA", (W, W), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    cs = S * math.cos(math.radians(30))
    P = lambda x, y: (x * k, y * k)  # noqa: E731
    top, ul, ur = (C, C - S), (C - cs, C - S / 2), (C + cs, C - S / 2)
    bot, ll, lr, mid = (C, C + S), (C - cs, C + S / 2), (C + cs, C + S / 2), (C, C)
    d.polygon([P(*v) for v in (top, ur, lr, bot, ll, ul)], fill=(255, 255, 255, 255))
    lw = max(1, round(LINE * k))
    clear = (0, 0, 0, 0)

    def line(pts):
        pts = [P(*p) for p in pts]
        r = lw / 2
        for a, b in zip(pts, pts[1:]):
            d.line([a, b], fill=clear, width=lw)
        for x, y in pts[1:-1]:
            d.ellipse((x - r, y - r, x + r, y + r), fill=clear)

    # The three inner edges (the "Y").
    for v in (ul, ur, bot):
        line([mid, v])

    # The grass rim on the left (ul→mid) and right (mid→ur) faces, stepped per texel.
    def face(a, b, steps):
        n = len(steps)
        # Inset from the face's edges so the rim never touches the outline or the Y.
        t0 = LINE * 1.8 / abs(b[0] - a[0])
        at = lambda t, h: (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t + S * h / 16)  # noqa: E731
        pts = [at(t0, steps[0])]
        for i in range(1, n):
            if steps[i] != steps[i - 1]:
                pts += [at(i / n, steps[i - 1]), at(i / n, steps[i])]
        pts.append(at(1 - t0, steps[-1]))
        line(pts)

    face(ul, mid, RIM)
    face(mid, ur, [4, 5, 4, 4, 6, 4, 5, 4])
    return img.resize((px, px), Image.LANCZOS)


def legacy(px: int) -> Image.Image:
    # Pre-8.0 launchers: a rounded green square with the visible 72 dp of the foreground.
    big = px * 108 // 72
    fg = foreground(big)
    off = (big - px) // 2
    fg = fg.crop((off, off, off + px, off + px))
    W = px * SS
    mask = Image.new("L", (W, W), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, W - 1, W - 1), radius=W * 0.22, fill=255)
    mask = mask.resize((px, px), Image.LANCZOS)
    bg = Image.new("RGBA", (px, px), GREEN)
    out = Image.alpha_composite(bg, fg)
    out.putalpha(mask)
    return out


def main():
    for name, m in DENSITIES.items():
        folder = RES / f"mipmap-{name}"
        foreground(round(108 * m)).save(folder / "ic_launcher_foreground.png", optimize=True)
        legacy(round(48 * m)).save(folder / "ic_launcher.png", optimize=True)
    if len(sys.argv) > 1:
        # A preview: the adaptive icon as a circle and a rounded square, and the legacy icon.
        fg = foreground(432)
        tile = Image.alpha_composite(Image.new("RGBA", (432, 432), GREEN), fg).crop((72, 72, 360, 360))
        sheet = Image.new("RGBA", (288 * 3 + 160, 288 + 80), (238, 238, 238, 255))
        for i, r in enumerate((0.5, 0.22)):
            m = Image.new("L", (288 * SS, 288 * SS), 0)
            ImageDraw.Draw(m).rounded_rectangle((0, 0, 288 * SS - 1, 288 * SS - 1), radius=288 * SS * r, fill=255)
            sheet.paste(tile, (40 + i * 328, 40), m.resize((288, 288), Image.LANCZOS))
        small = legacy(96)
        sheet.paste(small, (40 + 2 * 328, 40 + 96), small)
        small = legacy(48)
        sheet.paste(small, (40 + 2 * 328 + 120, 40 + 120), small)
        sheet.convert("RGB").save(sys.argv[1])


if __name__ == "__main__":
    main()
