//! Grain scheduler: decides when / where / how each grain plays and
//! pushes it to the gateware `SwarmEngine` through CSRs.

use crate::pac;
use crate::options::Quantize;
use crate::grain;
use micromath::F32Ext;
use pac::constants::*;

pub const FS: f32 = AUDIO_FS as f32;
const EDGE: f32 = 64.0;
const TICK_MS: u32 = 5; // must match TICK_PERIOD_MS in main.rs // keep grains this many samples away from buffer ends

#[derive(Clone, Copy)]
pub struct Params {
    pub density_hz: f32,
    pub size_ms: f32,
    pub size_mul: f32,          // from the size CV and the spray
    pub position_s: f32,
    pub spray_s: f32,
    pub pitch_semis: f32,
    pub spread_semis: f32,
    pub quantize: Quantize,
    pub reverse: f32,   // 0..1 probability
    pub mix: f32,       // 0..1
    pub feedback: f32,  // 0..0.95
    pub blur: f32,      // 0..1 reverb send
    pub freeze: bool,
    pub env: u8,        // grain envelope shape index
    pub win_s: f32,     // loop window: grains read at most this far back
    pub gate: bool,     // false = no new grains (gate mode, out1 not touched)
    pub pos: u8,        // loop position pointer: which needle (0..WAVE_BUCKETS) is lit
}

/// Static info about a voice, remembered at spawn time (for drawing).
#[derive(Clone, Copy, Default)]
pub struct VoiceMeta {
    pub semis: f32,
}

/// Live voice state, read back from the engine (for drawing).
#[derive(Clone, Copy, Default)]
pub struct VoiceView {
    pub active: bool,
    pub delay: f32,   // samples behind the write head
    pub env: f32,     // 0..1 window position
    pub age_ms: u32,  // time since spawn
    pub meta: VoiceMeta,
}

pub struct Swarm {
    regs: pac::SWARM_PERIPH,
    rng: fastrand::Rng,
    acc: f32,
    age: [u32; N_VOICES],
    clock: u32,
    meta: [VoiceMeta; N_VOICES],
    /// voices triggered in this tick (the engine may not report them as active yet)
    claimed: u16,
    /// debug: grains handed to the engine since start
    pub spawned: u32,
    // equal-power mix gains, only recomputed when the mix moves
    m_dry: grain::Memo,
    m_wet: grain::Memo,
}

impl Swarm {
    pub fn new(regs: pac::SWARM_PERIPH) -> Self {
        Self {
            regs,
            rng: fastrand::Rng::with_seed(0x5EED_6A11),
            acc: 0.0,
            age: [0; N_VOICES],
            clock: 0,
            meta: [VoiceMeta::default(); N_VOICES],
            claimed: 0,
            spawned: 0,
            m_dry: grain::Memo::new(),
            m_wet: grain::Memo::new(),
        }
    }

    /// Grain length in ms: SIZE (x size CV and spray), 150 ms .. 2 s.
    pub fn grain_ms(&self, p: &Params) -> f32 {
        (p.size_ms * p.size_mul).max(150.0).min(2000.0)
    }

    /// Call every tick (`dt` seconds). Updates mix registers and spawns grains.
    pub fn tick(&mut self, p: &Params, dt: f32) {
        // Equal-power dry/wet crossfade.
        const HALF_PI: f32 = core::f32::consts::FRAC_PI_2;
        let dry = self.m_dry.get(p.mix, |m| (m * HALF_PI).cos());
        let wet = self.m_wet.get(p.mix, |m| (m * HALF_PI).sin());
        let q = |x: f32| (x.max(0.0).min(1.0) * 32767.0) as u16;
        self.regs.dry().write(|w| unsafe { w.value().bits(q(dry)) });
        self.regs.wet().write(|w| unsafe { w.value().bits(q(wet)) });
        self.regs.feedback().write(|w| unsafe { w.value().bits(q(p.feedback)) });
        self.regs.blur().write(|w| unsafe { w.value().bits(q(p.blur)) });
        self.regs.flags().write(|w| unsafe { w.freeze().bit(p.freeze).env().bits(p.env) });

        self.clock = self.clock.wrapping_add(1);
        // gate closed: nothing is spawned and no grains pile up
        self.acc = if p.gate { self.acc + p.density_hz * dt } else { 0.0 };
        self.claimed = 0;
        let mut n = 0;
        while self.acc >= 1.0 && n < 8 {
            self.acc -= 1.0;
            self.spawn(p);
            n += 1;
        }
        if self.acc > 4.0 {
            self.acc = 0.0;
        }
    }

    fn spawn(&mut self, p: &Params) {
        // all voices busy: leave this grain out (stealing one would cut it off with a click)
        let busy = self.regs.active().read().mask().bits() | self.claimed;
        let Some(voice) = grain::pick_voice(busy, N_VOICES) else { return };
        let want_len = (self.grain_ms(p) * 0.001 * FS).max(grain::MIN_LEN);
        let rng = &mut self.rng;

        // Pitch: base + random spread, THEN snapped to the scale (so spread respects the quantizer).
        let off = (rng.f32() * 2.0 - 1.0) * p.spread_semis;
        let semis = p.quantize.snap(p.pitch_semis + off);
        let mut speed = 2.0f32.powf(semis / 12.0);
        if rng.f32() < p.reverse {
            speed = -speed;
        }

        // Read position: somewhere in [position, position + spray] seconds ago. The grain is
        // placed (and shortened if need be) so that it never runs out of the readable range.
        let size = DELAYLN_SIZE_SAMPLES as f32;
        let lo = EDGE;
        let hi = (p.win_s * FS).min(size - EDGE).max(lo + 256.0);
        let want_d0 = (p.position_s + rng.f32() * p.spray_s) * FS + EDGE;
        let Some(grain::Placement { d0, len }) = grain::place(want_len, speed, p.freeze, want_d0, lo, hi) else { return };

        // normalised for grain overlap: at most N_VOICES grains sound at once. 0.707 = the level
        // a centred grain had in the former stereo engine.
        let overlap = (p.density_hz * len / FS).max(1.0).min(N_VOICES as f32);
        let gain = (core::f32::consts::FRAC_1_SQRT_2 / overlap.sqrt() * 32767.0) as u16;

        let env_inc = ((1u32 << ENV_BITS) as f32 / len) as u32;
        let delay_q = (d0 * (1u32 << DELAY_FRAC_BITS) as f32) as u32;
        let speed_q = (speed * (1u32 << DELAY_FRAC_BITS) as f32) as i32;

        self.claimed |= 1 << voice;
        self.age[voice] = self.clock;
        self.meta[voice] = VoiceMeta { semis };

        self.regs.t_delay().write(|w| unsafe { w.value().bits(delay_q) });
        self.regs.t_speed().write(|w| unsafe { w.value().bits(speed_q as u32) });
        self.regs.t_inc().write(|w| unsafe { w.value().bits(env_inc) });
        self.regs.t_gain().write(|w| unsafe { w.value().bits(gain) });
        self.regs.trigger().write(|w| unsafe { w.voice().bits(voice as u8) });
        self.spawned = self.spawned.wrapping_add(1);
    }

    /// debug: bit mask of voices the engine reports as active
    pub fn active_mask(&self) -> u16 {
        self.regs.active().read().mask().bits()
    }

    pub fn view(&self) -> [VoiceView; N_VOICES] {
        let mut out = [VoiceView::default(); N_VOICES];
        for (v, o) in out.iter_mut().enumerate() {
            self.regs.select().write(|w| unsafe { w.voice().bits(v as u8) });
            let ph = self.regs.s_phase().read().value().bits();
            let d = self.regs.s_delay().read().value().bits() as i32;
            let active = (ph >> 31) != 0;
            let p = (ph & ((1 << ENV_BITS) - 1)) as f32 / (1u32 << ENV_BITS) as f32;
            let s = (p * core::f32::consts::PI).sin();
            *o = VoiceView {
                active,
                delay: d as f32 / (1u32 << DELAY_FRAC_BITS) as f32,
                env: s * s,
                age_ms: self.clock.wrapping_sub(self.age[v]).saturating_mul(TICK_MS),
                meta: self.meta[v],
            };
        }
        out
    }
}
