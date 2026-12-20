"""Simulation check for the static logo overlay: a scan of a 720x720 frame with the logo
enabled must reproduce the logical logo bitmap, rotated for Rotation.LEFT."""
import sys
from amaranth import *
from amaranth.hdl import ClockDomain
from amaranth.sim import Simulator
sys.path.insert(0, __file__.rsplit('/test/', 1)[0])
import top as T

H = 720            # square round screen
LX0, LY0 = 294, 324            # logical symbol origin (centred)
X0 = H - 1 - (LY0 + T.LOGO_H - 1)   # DVI-space window origin
Y0 = LX0
INTEN, COL = 5, 15

def main(glyph):
    ov = T.LogoOverlay()
    m = Module()
    m.domains.sync = ClockDomain()
    m.domains.dvi = ClockDomain()
    m.submodules.ov = ov
    sim = Simulator(m)
    sim.add_clock(1e-6, domain="sync")
    sim.add_clock(1e-6, domain="dvi")
    rom = T.logo_rom()
    results = {}

    async def drive(ctx):
        ctx.set(ov.glyph, glyph); ctx.set(ov.enable, 1); ctx.set(ov.color, COL); ctx.set(ov.intensity, INTEN)
        ctx.set(ov.x0, X0); ctx.set(ov.y0, Y0)
        for _ in range(8):
            await ctx.tick("dvi")
        # scan: x 0..H-1 (active), a few blank cycles between lines; only the rows we need
        for y in range(Y0 - 2, Y0 + T.LOGO_SCAN_H + 2):
            for x in range(-4, H):
                de = 1 if x >= 0 else 0
                ctx.set(ov.i.x, x); ctx.set(ov.i.y, y); ctx.set(ov.i.de, de)
                ctx.set(ov.i.pixel.intensity, 0); ctx.set(ov.i.pixel.color, 0)
                await ctx.tick("dvi")
        for _ in range(8):
            await ctx.tick("dvi")

    async def watch(ctx):
        # sample the output, tracking x/y that come out with each pixel (they are delayed together)
        while True:
            await ctx.tick("dvi")
            de, x, y, inten, col = ctx.get(ov.o.de), ctx.get(ov.o.x), ctx.get(ov.o.y), ctx.get(ov.o.pixel.intensity), ctx.get(ov.o.pixel.color)
            if de:
                results[(x, y)] = (inten, col)

    sim.add_testbench(drive)
    sim.add_testbench(watch, background=True)
    sim.run()

    bad = 0; lit = 0
    for dy in range(T.LOGO_SCAN_H):
        for dx in range(T.LOGO_SCAN_W):
            want = rom[glyph * T.LOGO_N + dy * T.LOGO_SCAN_W + dx]
            got = results.get((X0 + dx, Y0 + dy))
            if got is None:
                bad += 1; continue
            lit += want
            if want and got != (INTEN, COL): bad += 1
            if not want and got != (0, 0): bad += 1
    # nothing outside the window
    stray = sum(1 for (x, y), v in results.items()
                if v != (0, 0) and not (X0 <= x < X0 + T.LOGO_SCAN_W and Y0 <= y < Y0 + T.LOGO_SCAN_H))
    print(f"window pixels {T.LOGO_SCAN_W*T.LOGO_SCAN_H}, lit {lit}, mismatches {bad}, stray lit outside {stray}")
    assert bad == 0 and stray == 0 and lit > 300
    print("glyph", glyph, "overlay OK")

main(0); main(3); main(5)
main(7)
