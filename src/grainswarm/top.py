# SPDX-License-Identifier: CERN-OHL-S-2.0
#
# Out-of-tree Tiliqua bitstream, built on the Tiliqua SoC / DSP library
# by Seb Holzapfel (apfaudio).

"""
Nuffi Grain (v0.13.1, in development): live granular cloud with
particle visualization.

Audio on in0 is continuously recorded into a ~5 sec buffer.
The CPU spawns short windowed grains from random places in
the recent past, each with its own pitch and direction.
Every grain is drawn as a glowing particle (orbit view:
angle = time back, 12 o'clock = now, distance from the
centre = pitch; field view: x = time, y = pitch).

    .. code-block:: text

        ┌────┐
        │in0 │◄─ audio in
        │in1 │◄─ CV1, target selectable (default density; touch = freeze)
        │in2 │◄─ CV2, target selectable (default spread)
        │in3 │◄─ CV3, target selectable (default spray)
        └────┘
        ┌────┐
        │out0│──► mix out (dry + wet)
        │out1│──► same signal as out0
        │out2│──► wet only
        │out3│──► grain trigger pulses
        └────┘

Up to 8 grains play at once; while all are busy no new one
starts. Touching in1 while nothing is patched into it freezes
the buffer while held. Holding the encoder 1.5 s (release
before 3 s) randomises the sound (as RAND in the ring).

SPRAY (menu and CV) also sets the grain length: +1 s of spray
= +0.4 octave of SIZE (none at 0.5 s). A grain that would run
out of the buffer is shortened. **FREEZE** stops recording,
so the swarm keeps playing from the frozen buffer.
**FEEDBACK** sends the cloud back into the buffer for
evolving textures.
"""

import math
import os
import sys

from amaranth import *
from amaranth.lib import data, stream, wiring
from amaranth.lib.memory import Memory
from amaranth.lib.wiring import In, Out, connect, flipped
from amaranth_soc import csr

from tiliqua import dsp
from tiliqua.build import sim
from tiliqua.build.cli import top_level_cli
from tiliqua.build.types import BitstreamHelp
from tiliqua.dsp import ASQ
from tiliqua.periph import delay_line
from tiliqua.tiliqua_soc import TiliquaSoc
from tiliqua.video.types import Pixel, ScanPixel
from amaranth.lib.cdc import FFSynchronizer
try:
    from . import envshapes
except ImportError:
    import envshapes


def _sat16(x):
    return Mux(x > 32767, 32767, Mux(x < -32768, -32768, x))


class Blur(wiring.Component):
    """
    Reverb-like smear behind the swarm: a 4-line shuffling feedback delay (the Tiliqua library
    Diffuser, small SRAM delay lines). Once per audio frame the engine hands over the wet sample
    (`strobe`), scaled by `send`; the diffused result is held on `out` and added to the wet signal
    by the engine on the next frame.
    """

    DELAYS = [1201, 1699, 2503, 3191]
    SIZES  = [2048, 2048, 4096, 4096]

    def __init__(self):
        super().__init__({
            "send":   In(unsigned(16)),     # Q1.15 send gain
            "x":      In(signed(16)),
            "strobe": In(1),
            "out":    Out(signed(16)),
        })

    def elaborate(self, platform):
        m = Module()
        lines = [dsp.DelayLine(max_delay=n) for n in self.SIZES]
        dsp.named_submodules(m.submodules, lines)
        m.submodules.diffuser = diffuser = dsp.delay_effect.Diffuser(lines, delays=self.DELAYS)

        xs = Signal(signed(16))
        pend = Signal()
        sx = Signal(signed(32))
        m.d.comb += sx.eq(self.x * self.send.as_signed())
        with m.If(self.strobe):
            m.d.sync += [xs.eq(sx >> 15), pend.eq(1)]
        m.d.comb += [
            diffuser.i.valid.eq(pend),
            diffuser.i.payload.as_value().eq(Cat(xs, xs, Const(0, 16), Const(0, 16))),
            diffuser.o.ready.eq(1),
        ]
        with m.If(diffuser.i.valid & diffuser.i.ready & ~self.strobe):
            m.d.sync += pend.eq(0)
        o0 = diffuser.o.payload.as_value()[0:16].as_signed()
        o1 = diffuser.o.payload.as_value()[16:32].as_signed()
        with m.If(diffuser.o.valid):
            m.d.sync += self.out.eq((o0 + o1) >> 1)
        return m


class SwarmEngine(wiring.Component):

    """
    Time-multiplexed grain engine. Once per audio frame:

      1. take one input frame, write ``in0 + feedback * wet`` into the delay line
         (skipped while frozen, which also stops the write pointer),
      2. for each active voice: read 2 adjacent samples (linear interpolation),
         apply the envelope window and the voice gain, accumulate,
      3. mix dry/wet and emit one output frame.

    Voice delays are fixed point (``FRAC`` fractional bits), measured in samples
    behind the write head. Every frame each voice moves by ``(1 - speed)`` (or
    ``-speed`` while frozen), so speed 1.0 replays at the original pitch even
    while the buffer keeps recording. Voices that would leave the valid region
    of the buffer are killed.
    """

    FRAC = 12
    ENV_BITS = 24

    def __init__(self, delayln, n_voices):
        self.delayln = delayln
        self.tap = delayln.add_tap()
        self.n = n_voices
        self.aw = delayln.address_width
        super().__init__({
            "i":            In(stream.Signature(data.ArrayLayout(ASQ, 4))),
            "o":            Out(stream.Signature(data.ArrayLayout(ASQ, 4))),
            "dl_w":         Out(stream.Signature(ASQ)),
            # Controls (Q1.15 gains, 0..32767)
            "freeze":       In(1),
            "env_shape":    In(3),      # grain envelope: index into envshapes.NAMES
            "blur":         In(unsigned(16)),   # blur send (Q1.15), 0 = off
            "dry":          In(unsigned(16)),
            "wet":          In(unsigned(16)),
            "fb":           In(unsigned(16)),
            # Grain trigger (strobe + parameters)
            "trig":         In(1),
            "trig_voice":   In(unsigned(8)),
            "trig_delay":   In(unsigned(32)),
            "trig_speed":   In(signed(32)),
            "trig_env_inc": In(unsigned(32)),
            "trig_gain":    In(unsigned(16)),
            # Status (for visualization)
            "sel":          In(unsigned(8)),
            "sel_delay":    Out(unsigned(32)),
            "sel_phase":    Out(unsigned(32)),
            "active":       Out(unsigned(16)),
        })

    def elaborate(self, platform):
        m = Module()
        n, FRAC = self.n, self.FRAC
        ONE = 1 << FRAC
        max_delay = self.delayln.max_delay

        # Envelope ROM: 8 shapes x 256 entries Q1.15 (envshapes.NAMES order), 0 = Hann, 6 = wau, 7 = puppet
        m.submodules.env_rom = env_rom = Memory(shape=unsigned(16), depth=8 * 256, init=envshapes.table(256))
        env_rd = env_rom.read_port()

        # Blur (reverb behind the swarm): wet in at MIX0, diffused result added next frame
        m.submodules.blur = blur = Blur()
        m.d.comb += blur.send.eq(self.blur)

        # Per-voice state
        dshape = signed(self.aw + FRAC + 2)
        delay  = Array(Signal(dshape, name=f"delay{k}") for k in range(n))
        speed  = Array(Signal(signed(32), name=f"speed{k}") for k in range(n))
        phase  = Array(Signal(unsigned(self.ENV_BITS + 1), name=f"phase{k}") for k in range(n))
        inc    = Array(Signal(unsigned(self.ENV_BITS), name=f"inc{k}") for k in range(n))
        gain   = Array(Signal(signed(18), name=f"gain{k}") for k in range(n))
        active = Array(Signal(name=f"active{k}") for k in range(n))

        m.d.comb += [
            self.active.eq(Cat(*active)),
            self.sel_delay.eq(delay[self.sel]),
            self.sel_phase.eq(Cat(phase[self.sel][:self.ENV_BITS], Const(0, 7), active[self.sel])),
        ]

        # Latch CPU triggers until the engine is between frames.
        pend       = Signal()
        p_voice    = Signal(range(n))
        p_delay    = Signal(32)
        p_speed    = Signal(signed(32))
        p_inc      = Signal(self.ENV_BITS)
        p_gain     = Signal(16)
        with m.If(self.trig):
            m.d.sync += [
                pend.eq(1),
                p_voice.eq(self.trig_voice),
                p_delay.eq(self.trig_delay),
                p_speed.eq(self.trig_speed),
                p_inc.eq(self.trig_env_inc),
                p_gain.eq(self.trig_gain),
            ]

        # Shared registered multiplier: 18x18 signed.
        ma = Signal(signed(18))
        mb = Signal(signed(18))
        mz = Signal(signed(36))
        m.d.comb += mz.eq(ma * mb)

        v      = Signal(range(n))
        in0    = Signal(signed(16))
        s0     = Signal(signed(16))
        s1     = Signal(signed(16))
        s      = Signal(signed(16))
        acc    = Signal(signed(40))
        wet    = Signal(signed(16))
        dry_v  = Signal(signed(36))
        fb_v   = Signal(signed(36))
        out    = Signal(signed(16))
        mix    = Signal(signed(37))   # unsaturated dry + wet (Q.15)
        pulse  = Signal(range(1024))
        dint   = Signal(signed(self.aw + 2))
        frac   = Signal(FRAC)

        m.d.comb += [
            dint.eq(delay[v] >> FRAC),
            frac.eq(delay[v][:FRAC]),
            env_rd.addr.eq(Cat(phase[v][self.ENV_BITS - 8:self.ENV_BITS], self.env_shape)),
        ]

        pulse_raw = round(5.0 / 8.192 * 32768)

        with m.FSM() as fsm:
            with m.State('IDLE'):
                with m.If(pend & ~self.trig):
                    m.d.sync += [
                        pend.eq(0),
                        delay[p_voice].eq(p_delay),
                        speed[p_voice].eq(p_speed),
                        phase[p_voice].eq(0),
                        inc[p_voice].eq(p_inc),
                        gain[p_voice].eq(p_gain),
                        active[p_voice].eq(1),
                        pulse.eq(480),  # ~10ms trigger pulse
                    ]
                with m.Else():
                    m.d.comb += self.i.ready.eq(1)
                    with m.If(self.i.valid):
                        m.d.sync += [
                            in0.eq(self.i.payload.as_value()[0:16].as_signed()),
                            ma.eq(self.fb),
                            mb.eq(wet),
                        ]
                        m.next = 'FB'
            with m.State('FB'):
                m.d.sync += fb_v.eq(mz)
                m.next = 'FBSUM'
            with m.State('FBSUM'):
                m.d.sync += self.dl_w.payload.as_value().eq(_sat16(in0 + (fb_v >> 15)))
                m.next = 'WRITE'
            with m.State('WRITE'):
                with m.If(self.freeze):
                    m.next = 'VSTART'
                with m.Else():
                    m.d.comb += self.dl_w.valid.eq(1)
                    with m.If(self.dl_w.ready):
                        m.next = 'VSTART'
            with m.State('VSTART'):
                m.d.sync += [v.eq(0), acc.eq(0)]
                m.next = 'VCHK'
            with m.State('VCHK'):
                with m.If(~active[v]):
                    m.next = 'VNEXT'
                with m.Elif((dint < 2) | (dint > (max_delay - 3))):
                    m.d.sync += active[v].eq(0)
                    m.next = 'VNEXT'
                with m.Else():
                    m.next = 'T0A'
            with m.State('T0A'):
                m.d.comb += [
                    self.tap.i.valid.eq(1),
                    self.tap.i.payload.eq(dint),
                ]
                with m.If(self.tap.i.ready):
                    m.next = 'T0R'
            with m.State('T0R'):
                m.d.comb += self.tap.o.ready.eq(1)
                with m.If(self.tap.o.valid):
                    m.d.sync += s0.eq(self.tap.o.payload.as_value())
                    m.next = 'T1A'
            with m.State('T1A'):
                m.d.comb += [
                    self.tap.i.valid.eq(1),
                    self.tap.i.payload.eq(dint + 1),
                ]
                with m.If(self.tap.i.ready):
                    m.next = 'T1R'
            with m.State('T1R'):
                m.d.comb += self.tap.o.ready.eq(1)
                with m.If(self.tap.o.valid):
                    # interpolate between dint (newer) and dint+1 (older)
                    m.d.sync += [
                        ma.eq(self.tap.o.payload.as_value() - s0),
                        mb.eq(Cat(Const(0, 15 - FRAC), frac)),
                    ]
                    m.next = 'INTERP'
            with m.State('INTERP'):
                m.d.sync += s.eq(_sat16(s0 + (mz >> 15)))
                m.next = 'ENV0'
            with m.State('ENV0'):
                m.d.sync += [ma.eq(s), mb.eq(env_rd.data)]
                m.next = 'ENV1'
            with m.State('ENV1'):
                m.d.sync += [ma.eq(mz >> 15), mb.eq(gain[v])]
                m.next = 'GAIN'
            with m.State('GAIN'):
                m.d.sync += acc.eq(acc + mz)
                m.next = 'VUPD'
            with m.State('VUPD'):
                nxt = phase[v] + inc[v]
                m.d.sync += [
                    delay[v].eq(delay[v] + Mux(self.freeze, 0, ONE) - speed[v]),
                    phase[v].eq(nxt),
                ]
                with m.If(nxt[self.ENV_BITS]):
                    m.d.sync += active[v].eq(0)
                m.next = 'VNEXT'
            with m.State('VNEXT'):
                with m.If(v == n - 1):
                    m.next = 'MIX0'
                with m.Else():
                    m.d.sync += v.eq(v + 1)
                    m.next = 'VCHK'
            with m.State('MIX0'):
                w = _sat16(acc >> 15)
                m.d.comb += [blur.x.eq(w), blur.strobe.eq(1)]
                m.d.sync += [
                    wet.eq(_sat16(w + blur.out)),
                    ma.eq(self.dry),
                    mb.eq(in0),
                ]
                m.next = 'MIX1'
            with m.State('MIX1'):
                m.d.sync += [dry_v.eq(mz), ma.eq(self.wet), mb.eq(wet)]
                m.next = 'MIX2'
            with m.State('MIX2'):
                m.d.sync += mix.eq(dry_v + mz)
                m.next = 'MIXS'
            with m.State('MIXS'):
                m.d.sync += out.eq(_sat16(mix >> 15))
                m.next = 'OUT'
            with m.State('OUT'):
                m.d.comb += [
                    self.o.valid.eq(1),
                    self.o.payload.as_value().eq(Cat(
                        out, out, wet,
                        Mux(pulse != 0, pulse_raw, 0)[:16])),
                ]
                with m.If(self.o.ready):
                    with m.If(pulse != 0):
                        m.d.sync += pulse.eq(pulse - 1)
                    m.next = 'IDLE'

        return m


class SwarmPeripheral(wiring.Component):

    class Flags(csr.Register, access="rw"):
        freeze: csr.Field(csr.action.RW, unsigned(1))
        env:      csr.Field(csr.action.RW, unsigned(3))

    class Gain(csr.Register, access="rw"):
        value: csr.Field(csr.action.RW, unsigned(16))

    class Word(csr.Register, access="rw"):
        value: csr.Field(csr.action.RW, unsigned(32))

    class Trigger(csr.Register, access="w"):
        voice: csr.Field(csr.action.W, unsigned(8))

    class Select(csr.Register, access="rw"):
        voice: csr.Field(csr.action.RW, unsigned(8))

    class Status(csr.Register, access="r"):
        value: csr.Field(csr.action.R, unsigned(32))

    class ActiveMask(csr.Register, access="r"):
        mask: csr.Field(csr.action.R, unsigned(16))

    def __init__(self, engine):
        self.engine = engine
        regs = csr.Builder(addr_width=7, data_width=8)
        self._flags     = regs.add("flags",     self.Flags(),      offset=0x00)
        self._dry       = regs.add("dry",       self.Gain(),       offset=0x04)
        self._wet       = regs.add("wet",       self.Gain(),       offset=0x08)
        self._fb        = regs.add("feedback",  self.Gain(),       offset=0x0C)
        self._t_delay   = regs.add("t_delay",   self.Word(),       offset=0x10)
        self._t_speed   = regs.add("t_speed",   self.Word(),       offset=0x14)
        self._t_inc     = regs.add("t_inc",     self.Word(),       offset=0x18)
        self._t_gain    = regs.add("t_gain",    self.Gain(),       offset=0x1C)
        self._trigger   = regs.add("trigger",   self.Trigger(),    offset=0x20)
        self._select    = regs.add("select",    self.Select(),     offset=0x24)
        self._s_delay   = regs.add("s_delay",   self.Status(),     offset=0x28)
        self._s_phase   = regs.add("s_phase",   self.Status(),     offset=0x2C)
        self._active    = regs.add("active",    self.ActiveMask(), offset=0x30)
        self._blur      = regs.add("blur",      self.Gain(),       offset=0x40)
        self._bridge = csr.Bridge(regs.as_memory_map())
        super().__init__({
            "bus": In(csr.Signature(addr_width=regs.addr_width, data_width=regs.data_width)),
        })
        self.bus.memory_map = self._bridge.bus.memory_map

    def elaborate(self, platform):
        m = Module()
        m.submodules.bridge = self._bridge
        connect(m, flipped(self.bus), self._bridge.bus)
        e = self.engine
        m.d.comb += [
            e.freeze.eq(self._flags.f.freeze.data),
            e.env_shape.eq(self._flags.f.env.data),
            e.dry.eq(self._dry.f.value.data),
            e.wet.eq(self._wet.f.value.data),
            e.fb.eq(self._fb.f.value.data),
            e.blur.eq(self._blur.f.value.data),
            e.trig_delay.eq(self._t_delay.f.value.data),
            e.trig_speed.eq(self._t_speed.f.value.data),
            e.trig_env_inc.eq(self._t_inc.f.value.data),
            e.trig_gain.eq(self._t_gain.f.value.data),
            e.trig.eq(self._trigger.f.voice.w_stb),
            e.trig_voice.eq(self._trigger.f.voice.w_data),
            e.sel.eq(self._select.f.voice.data),
            self._s_delay.f.value.r_data.eq(e.sel_delay),
            self._s_phase.f.value.r_data.eq(e.sel_phase),
            self._active.f.mask.r_data.eq(e.active),
        ]

        return m



# ---------------------------------------------------------------------------
# Static centre logo, a beamracing video overlay (same hook xbeam's grid uses).
#
# The pixel stream between framebuffer and palette gets the logo added from a
# small ROM, so it never goes through the framebuffer: hardware persistence
# cannot fade or flicker it and the CPU draws nothing for it.
#
# The round screen (720x720) runs with `Rotation.LEFT`: a framebuffer pixel
# drawn at logical (x, y) is scanned out at DVI (H-1-y, x). The ROM is stored in
# scan order (rows = DVI y, columns = DVI x), already turned to match.
# ---------------------------------------------------------------------------

LOGO_W, LOGO_H, LOGO_STRIDE = 132, 72, 17    # logical size of one glyph (one envelope symbol)
N_GLYPHS = 8
LOGO_SCAN_W = LOGO_H                        # columns in scan order
LOGO_SCAN_H = LOGO_W                        # rows in scan order
LOGO_N = LOGO_SCAN_W * LOGO_SCAN_H          # bits per glyph


def logo_rom():
    """Eight 1-bit glyphs (one per grain envelope) in scan order, one after the other, each row-major
    (index = glyph * LOGO_N + scan_y * LOGO_SCAN_W + scan_x). Source: glyphs.bin."""
    path = os.path.join(os.path.dirname(os.path.realpath(__file__)), "glyphs.bin")
    with open(path, "rb") as f:
        raw = f.read()
    def bit(g, ly, lx):  # logical bitmap of glyph g
        return (raw[g * LOGO_H * LOGO_STRIDE + ly * LOGO_STRIDE + (lx >> 3)] >> (7 - (lx & 7))) & 1
    return [bit(g, LOGO_H - 1 - dx, dy)
            for g in range(N_GLYPHS) for dy in range(LOGO_SCAN_H) for dx in range(LOGO_SCAN_W)]


class LogoOverlay(wiring.Component):
    """
    ScanPixel -> ScanPixel. Adds the logo (intensity sum with saturation, the colour of the
    brighter of the two wins) inside a LOGO_SCAN_W x LOGO_SCAN_H window at (x0, y0) in DVI
    pixel space. All control inputs in 'sync' domain, video in 'dvi' domain.
    Latency: 4 dvi cycles, all of x/y/de/sync move together.
    """

    LATENCY = 4

    def __init__(self):
        super().__init__({
            "i": In(ScanPixel),
            "o": Out(ScanPixel),
            "enable": In(1),
            "color": In(4),
            "intensity": In(4),
            "glyph": In(3),
            "x0": In(12),
            "y0": In(12),
        })

    def elaborate(self, platform):
        m = Module()

        # control inputs: static while running, just bring them into the dvi domain
        en = Signal()
        col = Signal(4)
        inten = Signal(4)
        x0 = Signal(12)
        y0 = Signal(12)
        gl = Signal(3)
        m.submodules.ff_gl = FFSynchronizer(self.glyph, gl, o_domain="dvi")
        m.submodules.ff_en = FFSynchronizer(self.enable, en, o_domain="dvi")
        m.submodules.ff_col = FFSynchronizer(self.color, col, o_domain="dvi")
        m.submodules.ff_int = FFSynchronizer(self.intensity, inten, o_domain="dvi")
        m.submodules.ff_x0 = FFSynchronizer(self.x0, x0, o_domain="dvi")
        m.submodules.ff_y0 = FFSynchronizer(self.y0, y0, o_domain="dvi")

        rom = Memory(shape=unsigned(1), depth=len(logo_rom()), init=logo_rom())
        m.submodules.rom = rom
        rp = rom.read_port(domain="dvi")

        # stage 0: row base address, advanced once per line (no multiplier needed)
        prev_de = Signal()
        m.d.dvi += prev_de.eq(self.i.de)
        line_start = Signal()
        m.d.comb += line_start.eq(self.i.de & ~prev_de)
        rowbase = Signal(17)
        glbase = Array([g * LOGO_N for g in range(N_GLYPHS)])
        with m.If(line_start):
            with m.If(self.i.y == y0):
                m.d.dvi += rowbase.eq(glbase[gl])
            with m.Else():
                m.d.dvi += rowbase.eq(rowbase + LOGO_SCAN_W)

        # stage 1: position relative to the window
        p1 = Signal(ScanPixel)
        colx = Signal(signed(14))
        rowy = Signal(signed(14))
        m.d.dvi += [
            p1.eq(self.i),
            colx.eq(self.i.x - x0),
            rowy.eq(self.i.y - y0),
        ]

        # stage 2: inside the window? ROM address
        p2 = Signal(ScanPixel)
        inside2 = Signal()
        addr2 = Signal(17)
        m.d.dvi += [
            p2.eq(p1),
            inside2.eq(en & p1.de &
                       (colx >= 0) & (colx < LOGO_SCAN_W) &
                       (rowy >= 0) & (rowy < LOGO_SCAN_H)),
            addr2.eq(rowbase + colx[:14]),
        ]
        m.d.comb += rp.addr.eq(addr2)

        # stage 3: ROM data arrives one cycle after the address, together with p3
        p3 = Signal(ScanPixel)
        inside3 = Signal()
        m.d.dvi += [
            p3.eq(p2),
            inside3.eq(inside2),
        ]

        # stage 4: blend
        m.d.dvi += self.o.eq(p3)
        hit = Signal()
        m.d.comb += hit.eq(inside3 & rp.data[0])
        summed = Signal(5)
        m.d.comb += summed.eq(p3.pixel.intensity + inten)
        with m.If(hit):
            m.d.dvi += self.o.pixel.intensity.eq(Mux(summed > 15, 15, summed[:4]))
            m.d.dvi += self.o.pixel.color.eq(Mux(p3.pixel.intensity > inten, p3.pixel.color, col))

        return m


class LogoPeripheral(wiring.Component):
    """SoC controls for the logo overlay."""

    class Flags(csr.Register, access="w"):
        enable:    csr.Field(csr.action.W, unsigned(1))
        color:     csr.Field(csr.action.W, unsigned(4))
        intensity: csr.Field(csr.action.W, unsigned(4))
        glyph:     csr.Field(csr.action.W, unsigned(3))

    class Origin(csr.Register, access="w"):
        x0: csr.Field(csr.action.W, unsigned(12))
        y0: csr.Field(csr.action.W, unsigned(12))

    def __init__(self):
        self.overlay = LogoOverlay()

        regs = csr.Builder(addr_width=4, data_width=8)
        self._flags  = regs.add("flags",  self.Flags(),  offset=0x0)
        self._origin = regs.add("origin", self.Origin(), offset=0x4)
        self._bridge = csr.Bridge(regs.as_memory_map())

        super().__init__({
            "bus": In(csr.Signature(addr_width=regs.addr_width, data_width=regs.data_width)),
        })
        self.bus.memory_map = self._bridge.bus.memory_map

    def elaborate(self, platform):
        m = Module()
        m.submodules.bridge = self._bridge
        m.submodules.overlay = self.overlay
        wiring.connect(m, wiring.flipped(self.bus), self._bridge.bus)

        with m.If(self._flags.f.enable.w_stb):
            m.d.sync += self.overlay.enable.eq(self._flags.f.enable.w_data)
        with m.If(self._flags.f.color.w_stb):
            m.d.sync += self.overlay.color.eq(self._flags.f.color.w_data)
        with m.If(self._flags.f.intensity.w_stb):
            m.d.sync += self.overlay.intensity.eq(self._flags.f.intensity.w_data)
        with m.If(self._flags.f.glyph.w_stb):
            m.d.sync += self.overlay.glyph.eq(self._flags.f.glyph.w_data)
        with m.If(self._origin.f.x0.w_stb):
            m.d.sync += self.overlay.x0.eq(self._origin.f.x0.w_data)
        with m.If(self._origin.f.y0.w_stb):
            m.d.sync += self.overlay.y0.eq(self._origin.f.y0.w_data)

        return m


class GrainSwarmSoc(TiliquaSoc):

    module_docstring = sys.modules[__name__].__doc__

    bitstream_help = BitstreamHelp(
        brief="v0.13.1 granular cloud + particle visuals",
        io_left=['audio in', 'cv1 (default dens)', 'cv2 (default sprd)', 'cv3 (default spry)',
                 'mix out', 'mix out', 'wet out', 'grain trig'],
        io_right=['navigate menu', '', 'video out', '', '', '']
    )

    N_VOICES            = 8
    DELAYLN_SIZE        = 0x40000   # samples (~5.4 s @ 48 kHz)
    DELAYLN_START       = 0x800000  # byte offset in PSRAM, clear of framebuffer/bootinfo
    PERIPH_BASE         = 0x00001000

    def __init__(self, **kwargs):
        self.logo_periph = LogoPeripheral()
        super().__init__(finalize_csr_bridge=False,
                         fb_overlay=self.logo_periph.overlay, **kwargs)

        self.delayln = dsp.DelayLine(
            max_delay=self.DELAYLN_SIZE,
            psram_backed=True,
            addr_width_o=self.psram_periph.bus.addr_width,
            base=self.DELAYLN_START,
            write_triggers_read=False)
        self.psram_periph.add_master(self.delayln.bus)
        self.delayln_periph = delay_line.Peripheral(self.delayln, psram_base=self.psram_base)
        self.csr_decoder.add(self.delayln_periph.csr_bus, addr=self.PERIPH_BASE+0x100, name="delayln_periph0")

        self.engine = SwarmEngine(self.delayln, n_voices=self.N_VOICES)
        self.swarm_periph = SwarmPeripheral(self.engine)
        self.csr_decoder.add(self.swarm_periph.bus, addr=self.PERIPH_BASE, name="swarm_periph")
        self.csr_decoder.add(self.logo_periph.bus, addr=self.PERIPH_BASE+0x200, name="logo_periph")

        self.add_rust_constant(f"pub const N_VOICES: usize = {self.N_VOICES};\n")
        self.add_rust_constant(f"pub const DELAYLN_SIZE_SAMPLES: usize = 0x{self.DELAYLN_SIZE:x};\n")
        self.add_rust_constant(f"pub const DELAY_FRAC_BITS: u32 = {SwarmEngine.FRAC};\n")
        self.add_rust_constant(f"pub const ENV_BITS: u32 = {SwarmEngine.ENV_BITS};\n")

        self.finalize_csr_bridge()

    def elaborate(self, platform):
        m = Module()
        m.submodules.delayln = self.delayln
        m.submodules.delayln_periph = self.delayln_periph
        m.submodules.engine = self.engine
        m.submodules.swarm_periph = self.swarm_periph
        m.submodules.logo_periph = self.logo_periph

        m.submodules += super().elaborate(platform)

        pmod0 = self.pmod0_periph.pmod
        wiring.connect(m, pmod0.o_cal, self.engine.i)
        wiring.connect(m, self.engine.o, pmod0.i_cal)
        wiring.connect(m, self.engine.dl_w, self.delayln.i)

        if sim.is_hw(platform):
            # the bottom USB-C port is unused: keep its power switch off
            m.d.comb += platform.request("usb_vbus_en").o.eq(0)

        return m


if __name__ == "__main__":
    this_path = os.path.dirname(os.path.realpath(__file__))
    top_level_cli(GrainSwarmSoc, path=this_path,
                  archiver_callback=lambda archiver: archiver.with_option_storage())
