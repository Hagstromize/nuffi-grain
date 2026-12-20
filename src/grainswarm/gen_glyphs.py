"""Generate glyphs.bin: one 132x72 1-bit symbol per grain envelope (row-major, 17 bytes/row)."""
import sys
sys.path.insert(0, ".")
import envshapes as E
from PIL import Image, ImageDraw

W, H, STRIDE = 132, 72, 17


def draw_dog(d, S):
    """Easter egg for the "wau" envelope: a cute dog face as a line drawing, centred."""
    lw = int(2.6 * S)
    cx, cy = W / 2, H / 2 + 1
    box = lambda x0, y0, x1, y1: [x0 * S, y0 * S, x1 * S, y1 * S]
    # floppy ears: long drops, attached at the top of the head and hanging down outwards
    import math
    for side in (-1, 1):
        ax, ay, ang = cx + side * 20, cy - 24, side * 0.42     # attachment point, tilt (rad)
        pts = []
        for i in range(73):
            t = 2 * math.pi * i / 72
            ex, ey = 8.5 * math.sin(t), 20 - 20 * math.cos(t)   # drop hanging down from (0, 0)
            ex *= 1.0 if math.cos(t) > 0 else 1.25               # wider towards the tip
            rx = ex * math.cos(ang) + ey * math.sin(ang)          # lean the drop outwards
            ry = ey * math.cos(ang)
            pts.append(((ax + rx) * S, (ay + ry) * S))
        d.line(pts, fill=1, width=lw, joint="curve")
    # round face (drawn over the inner part of the ears)
    d.ellipse(box(cx - 27, cy - 32, cx + 27, cy + 32), fill=0, outline=1, width=lw)
    # eyes
    for ex in (cx - 11, cx + 11):
        d.ellipse(box(ex - 3.2, cy - 13, ex + 3.2, cy - 6.6), fill=1)
    # big round nose (filled)
    d.ellipse(box(cx - 7, cy - 1, cx + 7, cy + 8), fill=1)
    # mouth: little smile from under the nose, both sides
    d.line([(cx * S, (cy + 8) * S), (cx * S, (cy + 12) * S)], fill=1, width=lw)
    d.arc(box(cx - 11, cy + 4, cx, cy + 16), 20, 160, fill=1, width=lw)
    d.arc(box(cx, cy + 4, cx + 11, cy + 16), 20, 160, fill=1, width=lw)
    # tongue
    d.chord(box(cx - 5, cy + 12, cx + 5, cy + 24), 0, 180, outline=1, width=lw)
out = bytearray()
for k in range(8):
    S = 4  # supersample for smoother diagonals
    im = Image.new("1", (W * S, H * S), 0)
    d = ImageDraw.Draw(im)
    if E.NAMES[k] == "puppet":
        # the monkey-puppet head (v0.12.10): a fixed 132x72 bitmap in the same format, used as is
        pup = open("puppet_glyph.bin", "rb").read()
        assert len(pup) == H * STRIDE
        out += pup
        continue
    if E.NAMES[k] == "wau":
        draw_dog(d, S)
    else:
        x0, x1, yb, yt = 4, W - 5, H - 8, 6
        d.line([(2 * S, yb * S + 2 * S), ((W - 3) * S, yb * S + 2 * S)], fill=1, width=S)   # baseline
        pts = []
        n = 160
        for i in range(n + 1):
            x = i / n
            v = max(0.0, E.raw(k, x))
            pts.append(((x0 + x * (x1 - x0)) * S, (yb - v * (yb - yt)) * S))
        d.line(pts, fill=1, width=int(2.6 * S), joint="curve")
    im = im.resize((W, H), Image.LANCZOS).convert("L").point(lambda p: 255 if p > 110 else 0).convert("1")
    for y in range(H):
        row = [1 if im.getpixel((x, y)) else 0 for x in range(STRIDE * 8)] if False else [1 if (x < W and im.getpixel((x, y))) else 0 for x in range(STRIDE * 8)]
        for b in range(STRIDE):
            v = 0
            for bit in range(8):
                v = (v << 1) | row[b * 8 + bit]
            out.append(v)
    if k == 0:
        pass
open("glyphs.bin", "wb").write(out)
print(len(out))
# ascii preview of all
for k in range(8):
    print(E.NAMES[k])
    for y in range(0, H, 3):
        print("".join("#" if (out[k*H*STRIDE + y*STRIDE + (x>>3)] >> (7-(x&7))) & 1 else "." for x in range(0, W, 2)))
