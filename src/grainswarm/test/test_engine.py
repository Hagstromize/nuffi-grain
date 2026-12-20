"""Simulation checks for SwarmEngine (SRAM-backed delay line, small buffer)."""
import math, sys
import numpy as np
from amaranth import *
from amaranth.lib import wiring
from amaranth.sim import Simulator
from tiliqua import dsp
sys.path.insert(0, __file__.rsplit('/test/', 1)[0])
from top import SwarmEngine

FS = 48000
FRAC = SwarmEngine.FRAC

def run(speed, freeze=False, n_frames=3300, gain=32767, fb=0, dry=0, wet=32767, grain_len=1024, start_delay=1500, env=0):
    m = Module()
    dl = dsp.DelayLine(max_delay=4096, write_triggers_read=False)
    eng = SwarmEngine(dl, n_voices=4)
    m.submodules.dl = dl
    m.submodules.eng = eng
    wiring.connect(m, eng.dl_w, dl.i)
    sim = Simulator(m)
    sim.add_clock(1e-6)
    f_in = 375.0  # 128 samples per period
    outs = []
    async def tb(ctx):
        ctx.set(eng.dry, dry); ctx.set(eng.wet, wet); ctx.set(eng.fb, fb); ctx.set(eng.freeze, 0)
        ctx.set(eng.env_shape, env)
        ctx.set(eng.o.ready, 1)
        for k in range(n_frames):
            x = int(16000 * math.sin(2 * math.pi * f_in * k / FS))
            ctx.set(eng.i.payload, [x / 32768.0, 0, 0, 0])
            ctx.set(eng.i.valid, 1)
            while True:
                *_, rdy = await ctx.tick().sample(eng.i.ready)
                if rdy:
                    break
            ctx.set(eng.i.valid, 0)
            while True:
                *_, v, o = await ctx.tick().sample(eng.o.valid, eng.o.payload)
                if v:
                    break
            outs.append([x.as_float() for x in o])
            if k == 2000:
                ctx.set(eng.freeze, int(freeze))
                ctx.set(eng.trig_voice, 0)
                ctx.set(eng.trig_delay, start_delay << FRAC)
                ctx.set(eng.trig_speed, int(speed * (1 << FRAC)))
                ctx.set(eng.trig_env_inc, (1 << 24) // grain_len)
                ctx.set(eng.trig_gain, gain)
                ctx.set(eng.trig, 1); await ctx.tick(); ctx.set(eng.trig, 0)
    sim.add_testbench(tb)
    sim.run()
    return np.array(outs)

def dominant_freq(x):
    x = x - x.mean()
    w = np.hanning(len(x))
    sp = np.abs(np.fft.rfft(x * w, 8192))
    return np.argmax(sp) * FS / 8192

if __name__ == "__main__":
    ok = True
    for speed, expect in [(1.0, 375.0), (2.0, 750.0), (0.5, 187.5), (-1.0, 375.0)]:
        o = run(speed)
        grain = o[2002:2002+1000, 0]
        f = dominant_freq(grain)
        peak = np.abs(grain).max()
        # mono engine: a grain at full gain comes out at full level, identically on out0 and out1
        r_peak = np.abs(o[2002:3000, 1]).max()
        lr_diff = np.abs(o[2002:3000, 0] - o[2002:3000, 1]).max()
        good = abs(f - expect) < 30 and peak > 0.4 and lr_diff == 0
        ok &= good
        print(f"speed {speed:+.1f}: freq {f:7.1f} Hz (want {expect}), out0 peak {peak:.3f}, out1 peak {r_peak:.4f}, pulse {o[2003,3]:.2f} {'OK' if good else 'FAIL'}")
        # window: start and end of grain should be near zero
        print(f"   env edges: start {np.abs(o[2002:2010,0]).max():.4f} end {np.abs(o[2002+1015:2002+1030,0]).max():.4f} after {np.abs(o[2002+1100:2002+1200,0]).max():.4f}")
    # freeze: write pointer stops, grain still plays at original pitch from frozen material
    o = run(1.0, freeze=True)
    f = dominant_freq(o[2002:3000, 0]); good = abs(f-375) < 30
    ok &= good; print(f"freeze speed 1: freq {f:.1f} {'OK' if good else 'FAIL'}")
    # dry path
    o = run(1.0, dry=32767, wet=0)
    good = abs(o[1500:1600,0]).max() > 0.45; ok &= good; print("dry passthrough", 'OK' if good else 'FAIL')
    # envelope ROM slot 7 = "puppet" (v0.12.10: the former "sine", half sine, peak at 0.5): the
    # grain's amplitude follows the table shape
    import envshapes
    tab = np.array(envshapes.table(256)[7 * 256:8 * 256], dtype=float)
    o = run(1.0, env=7)
    g = np.abs(o[2002:2002 + 1024, 0])
    amp = np.array([g[i:i + 32].max() for i in range(0, 1024, 32)])
    ref = np.array([tab[(i * 256) // 1024:((i + 32) * 256) // 1024].max() for i in range(0, 1024, 32)])
    corr = np.corrcoef(amp, ref)[0, 1]
    peak = amp.argmax() / len(amp)
    good = corr > 0.95 and abs(peak - 0.5) < 0.08 and amp[0] < 0.2 * amp.max() and amp[-1] < 0.2 * amp.max()
    ok &= good; print(f"puppet envelope: correlation {corr:.3f}, peak at {amp.argmax() / len(amp):.2f} of the grain {'OK' if good else 'FAIL'}")
    print("ALL OK" if ok else "SOME FAILED")
    assert ok
