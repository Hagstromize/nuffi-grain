"""Grain envelope shapes (shared by the gateware ROM and the symbol generator)."""
import math

# v0.12.9: "sine" was replaced by "puppet"; the order is the ROM / menu / firmware enum order
# (index = ROM slot = glyph = EnvShape). "wau" is shown as "schniep" in the menu.
NAMES = ["hann", "triangle", "plateau", "gauss", "expodec", "rexpodec", "wau", "puppet"]

# "puppet" (easter egg, v0.12.10): the sound is the former "sine" shape, half sine sin(pi x),
# level-matched like before (byte-identical to the old slot 1). Its menu symbol is the
# monkey-puppet head, a fixed bitmap: puppet_glyph.bin, see gen_glyphs.py.


def raw(k, x):
    """Shape k (index into NAMES) at x in 0..1 (unnormalised, 0..1)."""
    return _raw_named(NAMES[k], x)


def _raw_named(name, x):
    k = ["hann", "sine", "triangle", "plateau", "gauss", "expodec", "rexpodec", "wau", "puppet"].index(name)
    if k == 8:    # puppet: the former "sine" (half sine)
        return _raw_named("sine", x)
    if k == 0:    # Hann
        return math.sin(math.pi * x) ** 2
    if k == 1:    # half sine
        return math.sin(math.pi * x)
    if k == 2:    # triangle
        return 1.0 - abs(2.0 * x - 1.0)
    if k == 3:    # plateau (Tukey, 50 % flat)
        a = 0.5
        if x < a / 2:
            return 0.5 * (1 + math.cos(2 * math.pi / a * (x - a / 2)))
        if x > 1 - a / 2:
            return 0.5 * (1 + math.cos(2 * math.pi / a * (x - 1 + a / 2)))
        return 1.0
    if k == 4:    # gauss
        g = lambda t: math.exp(-0.5 * ((t - 0.5) / 0.17) ** 2)
        return (g(x) - g(0)) / (1 - g(0))
    if k == 5:    # expodec: fast attack, long exponential decay
        if x < 0.04:
            return x / 0.04
        return math.exp(-5.0 * (x - 0.04) / 0.96) * min(1.0, (1.0 - x) / 0.05)
    if k == 6:    # rexpodec: slow swell, abrupt end
        return _raw_named("expodec", 1.0 - x)
    if k == 7:    # wau: "wau-wau", two barks (the second ~0.7 of the first) with a short gap
        def bark(t, a, b, amp):
            if t < a or t > b:
                return 0.0
            u = (t - a) / (b - a)                      # 0..1 inside the bark
            att = min(1.0, u / 0.08)                   # ~3 % of the grain: very fast attack
            body = math.exp(-0.5 * ((u - 0.22) / 0.16) ** 2) if u < 0.22 else math.exp(-4.0 * (u - 0.22))
            tail = min(1.0, (1.0 - u) / 0.08)          # short fade at the end of the bark
            return amp * att * body * tail
        v = bark(x, 0.00, 0.38, 1.0) + bark(x, 0.50, 0.88, 0.7)
        return max(0.0, min(1.0, v * min(1.0, (1.0 - x) / 0.03)))
    raise ValueError(k)


def table(n=256):
    """len(NAMES) (8) shapes x n entries, Q1.15, level-matched to Hann (equal RMS, peak capped at 1)."""
    ref = math.sqrt(sum(raw(0, (i + 0.5) / n) ** 2 for i in range(n)) / n)
    out = []
    for k in range(len(NAMES)):
        vals = [max(0.0, raw(k, (i + 0.5) / n)) for i in range(n)]
        rms = math.sqrt(sum(v * v for v in vals) / n)
        peak = max(vals)
        s = min(ref / rms, 1.0 / peak)
        out += [round(32767 * v * s) for v in vals]
    return out
