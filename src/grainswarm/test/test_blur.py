"""Blur reverb: an impulse in must come out smeared in time (energy after a few thousand
samples), decay away, and nothing may come out when send = 0."""
import sys
from amaranth import *
from amaranth.hdl import ClockDomain
from amaranth.sim import Simulator
sys.path.insert(0, __file__.rsplit('/test/', 1)[0])
import top as T

CYC = 400        # clocks per audio frame in the test (real: 1250, shorter is a stricter test)
FRAMES = 5000

def run(send):
    b = T.Blur()
    m = Module()
    m.domains.sync = ClockDomain()
    m.submodules.b = b
    sim = Simulator(m)
    sim.add_clock(1e-6)
    out = []
    async def tb(ctx):
        ctx.set(b.send, send)
        for f in range(FRAMES):
            ctx.set(b.x, 20000 if f == 0 else 0)
            ctx.set(b.strobe, 1)
            await ctx.tick()
            ctx.set(b.strobe, 0)
            for _ in range(CYC - 1):
                await ctx.tick()
            out.append(ctx.get(b.out))
    sim.add_testbench(tb)
    sim.run()
    return out

o = run(32767)
l = [abs(x) for x in o]
early = sum(l[:100]); mid = sum(l[1000:3000]); late = sum(l[3000:5000])
print("energy: first 100 frames", early, " frames 1000-3000", mid, " frames 3000-5000", late)
assert mid > 0, "no smeared tail"
assert max(l[1000:3000]) > 50, "tail too weak"
assert late < mid, "does not decay"
z = run(0)
assert max(abs(x) for x in z) == 0, "output with send = 0"
print("blur OK")
