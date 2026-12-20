//! Nuffi Grain graphics: palettes, round-screen overlay menu, orbit / field views.
//!
//! Findings that shaped this file (measured on a Tiliqua R5 with the round TLQ-SCREEN):
//! - Only 1-px lines and text are hardware accelerated. Fills, thick strokes and arcs from
//!   embedded-graphics plot pixel by pixel through a CSR and are far too slow.
//! - The whole screen can only take ~100 k plotted pixels per second, so a frame must stay
//!   below ~4 k pixels for ~25 fps. Black plates behind text cost the most: draw them only
//!   when the text changes.
//! - The CPU has no FPU: f32 sin/cos/sqrt/div in per-frame loops are very slow. Use the
//!   integer sine table and integer arithmetic.
//! - `mcycle` is not available (illegal instruction); use the CLINT `mtime` for timing.
//! - Main RAM is 16 KB for .bss + stack. Big static tables (a 4 KB logo cache) shrank the
//!   stack enough to crash.

use core::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use micromath::F32Ext;

use tiliqua_hal::dma_framebuffer::DMAFramebuffer;
use tiliqua_hal::embedded_graphics::prelude::*;
use tiliqua_hal::embedded_graphics::mono_font::{ascii::{FONT_6X10, FONT_7X13, FONT_9X15, FONT_9X15_BOLD, FONT_10X20}, MonoTextStyle};
use tiliqua_hal::embedded_graphics::primitives::{Line, PrimitiveStyle};
use tiliqua_hal::embedded_graphics::text::{Alignment, Text};
use tiliqua_lib::color::HI8;

use crate::options::*;
use crate::pac;
use crate::swarm::{Params, VoiceView, FS};
use pac::constants::*;

/// Hue reserved for UI text and guides.
pub const UI: u8 = 15;
// Per-palette roles, set by `write_palette`.
static ACCENT_H: AtomicU8 = AtomicU8::new(5);
static WAVE_H: AtomicU8 = AtomicU8::new(2);
static PITCH_MAX: AtomicU8 = AtomicU8::new(14);
static ARC_SCALE: AtomicU8 = AtomicU8::new(10);

/// Accent hue (spawn arc, selection) of the current palette.
pub fn accent() -> u8 { ACCENT_H.load(Ordering::Relaxed) }
fn wave_hue() -> u8 { WAVE_H.load(Ordering::Relaxed) }
fn pitch_max() -> f32 { PITCH_MAX.load(Ordering::Relaxed) as f32 }

const PI: f32 = core::f32::consts::PI;

fn c(h: u8, i: f32) -> HI8 {
    HI8::new(h, i.max(0.0).min(15.0) as u8)
}

struct Scheme {
    stops: &'static [(f32, [f32; 3])],
    ui: [f32; 3],
    accent: u8,
    wave: u8,
    pitch_max: u8,
    /// spawn-arc thickness, tenths (10 = normal)
    arc_scale: u8,
}

fn scheme(p: Palette) -> Scheme {
    match p {
        Palette::Aurora => Scheme {
            stops: &[(0.0, [58.0, 61.0, 255.0]), (5.0, [31.0, 209.0, 255.0]), (9.0, [77.0, 255.0, 196.0]),
                     (12.0, [200.0, 107.0, 255.0]), (14.0, [255.0, 95.0, 174.0])],
            ui: [150.0, 176.0, 200.0], accent: 5, wave: 2, pitch_max: 14, arc_scale: 10 },
        Palette::Cobalt => Scheme {
            stops: &[(0.0, [30.0, 70.0, 255.0]), (5.0, [90.0, 150.0, 255.0]), (7.0, [235.0, 238.0, 255.0]),
                     (9.0, [255.0, 190.0, 110.0]), (14.0, [255.0, 120.0, 20.0])],
            ui: [170.0, 178.0, 196.0], accent: 12, wave: 1, pitch_max: 14, arc_scale: 10 },
        Palette::Coral => Scheme {
            stops: &[(0.0, [0.0, 120.0, 130.0]), (5.0, [40.0, 200.0, 190.0]), (7.0, [230.0, 245.0, 240.0]),
                     (10.0, [255.0, 150.0, 120.0]), (14.0, [255.0, 85.0, 85.0])],
            ui: [168.0, 186.0, 184.0], accent: 12, wave: 3, pitch_max: 14, arc_scale: 10 },
        // Wismut: white grains, violet buffer rays, dark-yellow accent (spawn arc, selection)
        Palette::Wismut => Scheme {
            stops: &[(0.0, [232.0, 230.0, 245.0]), (11.0, [255.0, 255.0, 255.0]), (12.0, [150.0, 60.0, 230.0]),
                     (13.0, [226.0, 180.0, 40.0]), (14.0, [245.0, 200.0, 60.0])],
            ui: [180.0, 170.0, 205.0], accent: 13, wave: 12, pitch_max: 11, arc_scale: 17 },
        Palette::Ember => Scheme {
            stops: &[(0.0, [150.0, 10.0, 20.0]), (4.0, [235.0, 40.0, 20.0]), (8.0, [255.0, 120.0, 20.0]),
                     (11.0, [255.0, 190.0, 60.0]), (12.0, [40.0, 230.0, 210.0]), (14.0, [60.0, 255.0, 230.0])],
            ui: [200.0, 180.0, 165.0], accent: 13, wave: 2, pitch_max: 11, arc_scale: 10 },
        Palette::Phosphor => Scheme {
            stops: &[(0.0, [20.0, 120.0, 40.0]), (6.0, [50.0, 230.0, 90.0]), (11.0, [170.0, 255.0, 170.0]),
                     (12.0, [255.0, 180.0, 40.0]), (14.0, [255.0, 200.0, 80.0])],
            ui: [140.0, 190.0, 150.0], accent: 13, wave: 3, pitch_max: 11, arc_scale: 10 },
    }
}

/// Write one of the palettes into the palette RAM: hues 0-14 follow the pitch gradient,
/// hue 15 is the UI grey. Low levels are lifted so dim trails stay visible; bright levels
/// bloom towards white.
pub fn write_palette(fb: &mut impl DMAFramebuffer, p: Palette) {
    let sc = scheme(p);
    ACCENT_H.store(sc.accent, Ordering::Relaxed);
    WAVE_H.store(sc.wave, Ordering::Relaxed);
    PITCH_MAX.store(sc.pitch_max, Ordering::Relaxed);
    ARC_SCALE.store(sc.arc_scale, Ordering::Relaxed);
    for h in 0..16u8 {
        let base = if h == UI {
            sc.ui
        } else {
            let hf = h as f32;
            let st = sc.stops;
            let mut out = st[st.len() - 1].1;
            for k in 0..st.len() - 1 {
                let (h0, c0) = st[k];
                let (h1, c1) = st[k + 1];
                if hf <= h1 {
                    let t = (hf - h0) / (h1 - h0);
                    out = [c0[0] + (c1[0] - c0[0]) * t, c0[1] + (c1[1] - c0[1]) * t, c0[2] + (c1[2] - c0[2]) * t];
                    break;
                }
            }
            out
        };
        for i in 0..16u8 {
            let lvl = if i == 0 { 0.0 } else { 0.12 + 0.88 * (i as f32 / 15.0).powf(1.15) };
            let bloom = ((i as f32 - 11.0) / 4.0).max(0.0) * 0.55;
            let ch = |v: f32| ((v + (255.0 - v) * bloom) * lvl).min(255.0) as u8;
            fb.set_palette_rgb(i, h, ch(base[0]), ch(base[1]), ch(base[2]));
        }
    }
}


// The Tiliqua's graphics hardware only accelerates 1-px lines (and text).
// Anything else (fills, thick strokes, arcs) falls back to one CSR write per
// pixel and is far too slow. So everything below is built from 1-px lines,
// clipped to the screen (the line engine may stall on off-screen endpoints).

static SCREEN: AtomicU32 = AtomicU32::new((720 << 16) | 720);

fn screen() -> (i32, i32) {
    let s = SCREEN.load(Ordering::Relaxed);
    ((s >> 16) as i32, (s & 0xffff) as i32)
}

pub fn set_screen(w: u32, h: u32) {
    SCREEN.store((w << 16) | (h & 0xffff), Ordering::Relaxed);
}

/// 1-px line, both endpoints clamped onto the screen.
pub fn ln<D: DrawTarget<Color = HI8>>(d: &mut D, a: Point, b: Point, col: HI8) {
    let (w, h) = screen();
    let cl = |p: Point| Point::new(p.x.clamp(0, w - 1), p.y.clamp(0, h - 1));
    let (a, b) = (cl(a), cl(b));
    Line::new(a, b).into_styled(PrimitiveStyle::with_stroke(col, 1)).draw(d).ok();
}

/// Horizontal span, clipped (skipped if the row is off-screen).
fn hline<D: DrawTarget<Color = HI8>>(d: &mut D, x0: i32, x1: i32, y: i32, col: HI8) {
    let (w, h) = screen();
    if y < 0 || y >= h || x1 < 0 || x0 >= w {
        return;
    }
    ln(d, Point::new(x0.max(0), y), Point::new(x1.min(w - 1), y), col);
}

/// Filled disc as horizontal spans. Integer only (the CPU has no FPU);
/// `step` > 1 draws only every n-th row (for dim outer layers).
pub fn disc<D: DrawTarget<Color = HI8>>(d: &mut D, c: Point, r: i32, step: i32, col: HI8) {
    let mut hw = r;
    for dy in 0..=r {
        while hw > 0 && hw * hw + dy * dy > r * r {
            hw -= 1;
        }
        if dy % step != 0 {
            continue;
        }
        hline(d, c.x - hw, c.x + hw, c.y + dy, col);
        if dy != 0 {
            hline(d, c.x - hw, c.x + hw, c.y - dy, col);
        }
    }
}

/// Filled rectangle as horizontal spans.
pub fn plate<D: DrawTarget<Color = HI8>>(d: &mut D, x: i32, y: i32, w: i32, h: i32, col: HI8) {
    for yy in y..y + h {
        hline(d, x, x + w - 1, yy, col);
    }
}

fn sinq(i: i32) -> i32 { crate::trig::SIN[(i & 1023) as usize] as i32 }
fn cosq(i: i32) -> i32 { sinq(i + 256) }

/// Point at angle index `a` (1024 per turn, 0 = 3 o'clock, clockwise) and radius `r`.
pub fn pol(c: Point, r: i32, a: i32) -> Point {
    Point::new(c.x + ((cosq(a) * r) >> 15), c.y + ((sinq(a) * r) >> 15))
}

/// Arc between angle indices as a polyline, ~24 px per segment.
pub fn arc_idx<D: DrawTarget<Color = HI8>>(d: &mut D, c: Point, r: i32, a0: i32, a1: i32, col: HI8) {
    let segs = (((a1 - a0).abs() * r) / 3900).clamp(2, 64);
    let mut prev = pol(c, r, a0);
    for k in 1..=segs {
        let p = pol(c, r, a0 + (a1 - a0) * k / segs);
        ln(d, prev, p, col);
        prev = p;
    }
}

/// Circle outline, ~4-5 px segments (12..48 corners): the cost is ~ 2*pi*r pixels whatever the
/// corner count; more corners only add a little per-line overhead.
pub fn ring<D: DrawTarget<Color = HI8>>(d: &mut D, c: Point, r: i32, col: HI8) {
    let segs = (r * 3 / 2).clamp(12, 48);
    let mut prev = pol(c, r, 0);
    for k in 1..=segs {
        let p = pol(c, r, 1024 * k / segs);
        ln(d, prev, p, col);
        prev = p;
    }
}

/// One row of the CV table: what arrives on a jack, what it controls, and that target's current value.
pub struct CvRow<'a> {
    pub label: &'a str,
    pub name: &'a str,
    pub volts: heapless::String<8>,
    pub value: heapless::String<8>,
}

/// CV monitor in the middle of the ring (inside the signal ring), 3 rows:
///   in1  +1.2V mix   57%
/// The labels are redrawn every time (identical pixels keep them bright); the two changing
/// fields get a small black plate only when `fresh`, because plates are expensive.
pub fn draw_cv_table<D: DrawTarget<Color = HI8>>(d: &mut D, rows: &[CvRow; 3], fresh: &[bool; 3], w: u32, h: u32) {
    const CW: i32 = 7;
    let cx = w as i32 / 2;
    let x0 = cx - 11 * CW - CW / 2;
    let st = MonoTextStyle::new(&FONT_7X13, c(UI, 9.0));
    let hot = MonoTextStyle::new(&FONT_7X13, c(UI, 13.0)); // grey, a bit brighter than the labels
    for (n, r) in rows.iter().enumerate() {
        let y = h as i32 / 2 - 16 + 16 * n as i32;
        if fresh[n] {
            plate(d, x0 + 4 * CW, y - 10, 6 * CW, 14, HI8::new(0, 0));
            plate(d, x0 + 17 * CW, y - 10, 6 * CW, 14, HI8::new(0, 0));
        }
        Text::with_alignment(r.label, Point::new(x0, y), st, Alignment::Left).draw(d).ok();
        Text::with_alignment(&r.volts, Point::new(x0 + 4 * CW, y), hot, Alignment::Left).draw(d).ok();
        if !r.volts.trim().is_empty() && r.volts.trim() != "---" {
            Text::with_alignment("V", Point::new(x0 + 10 * CW, y), st, Alignment::Left).draw(d).ok();
        }
        Text::with_alignment(r.name, Point::new(x0 + 12 * CW, y), st, Alignment::Left).draw(d).ok();
        Text::with_alignment(&r.value, Point::new(x0 + 17 * CW, y), hot, Alignment::Left).draw(d).ok();
    }
}

/// Colour/intensity of the hardware logo overlay (hue index, intensity 0..15).
pub const LOGO_HUE: u8 = UI;
pub const LOGO_INTENSITY: u8 = 5;

/// Row under the centre symbol: name (right of it, grey) and value (left, bright) around the middle.
pub fn draw_last_row<D: DrawTarget<Color = HI8>>(d: &mut D, name: &str, value: &str, hot: bool, fresh: bool, y: i32, w: u32) {
    let cx = w as i32 / 2;
    let st = MonoTextStyle::new(&FONT_7X13, c(UI, 9.0));
    let vs = MonoTextStyle::new(&FONT_7X13, c(if hot { accent() } else { UI }, if hot { 15.0 } else { 13.0 }));
    if fresh {
        plate(d, cx - 112, y - 10, 224, 14, HI8::new(0, 0));
    }
    Text::with_alignment(name, Point::new(cx - 6, y), st, Alignment::Right).draw(d).ok();
    Text::with_alignment(value, Point::new(cx + 6, y), vs, Alignment::Left).draw(d).ok();
}

static mut STATUS_KEY: u32 = u32::MAX;

/// Status inside the circle: FROZEN at the bottom, RAND at the top.
pub fn draw_status<D: DrawTarget<Color = HI8>>(d: &mut D, frozen: bool, rand_armed: bool, w: u32, h: u32) {
    let m = w.min(h) as i32;
    let cx = w as i32 / 2;
    let y = h as i32 / 2 + m * 400 / 1000;
    let key = (frozen as u32) | ((rand_armed as u32) << 1);
    unsafe {
        if STATUS_KEY != key {
            plate(d, cx - 40, y - 12, 80, 18, HI8::new(0, 0));
            plate(d, cx - 20, h as i32 / 2 - m * 400 / 1000 - 14, 40, 20, HI8::new(0, 0));
            STATUS_KEY = key;
        }
    }
    if frozen {
        Text::with_alignment("FROZEN", Point::new(cx, y), MonoTextStyle::new(&FONT_6X10, c(accent(), 15.0)),
                             Alignment::Center).draw(d).ok();
    }
    // encoder held long enough: releasing now randomises (shown at the top, where the scene letter was)
    if rand_armed {
        Text::with_alignment("RAND", Point::new(cx, h as i32 / 2 - m * 400 / 1000),
                             MonoTextStyle::new(&FONT_9X15_BOLD, c(accent(), 15.0)), Alignment::Center).draw(d).ok();
    }
}

/// Read-only view of the recording buffer in PSRAM (for the waveform).
pub struct Buffer {
    regs: pac::DELAYLN_PERIPH0,
}

pub const WAVE_BUCKETS: usize = 60;

impl Buffer {
    pub fn new(regs: pac::DELAYLN_PERIPH0) -> Self {
        Self { regs }
    }

    /// Level (0..1) of each slice of the buffer, newest first. Mean absolute value over four
    /// contiguous 32-sample windows per slice (a mean is steadier than a peak of sparse samples,
    /// and contiguous reads hit the same PSRAM cache line). The windows sit on a fixed 32-sample
    /// grid of the buffer, so the same audio is measured again and again while the ring slides.
    pub fn envelope(&self, out: &mut [f32; WAVE_BUCKETS], win: usize) {
        let base = self.regs.base().read().base().bits() as *const i16;
        let size = self.regs.size().read().size_samples().bits() as usize;
        let wr = self.regs.wrpointer().read().wrpointer().bits() as usize;
        let stride = (win.min(size) / WAVE_BUCKETS).max(128);
        for (i, o) in out.iter_mut().enumerate() {
            let mut sum = 0u32;
            for k in 0..4 {
                let delay = i * stride + 1 + k * (stride / 4);
                let start = ((wr + size - (delay % size)) % size) & !31;
                // the gateware writes PSRAM behind the data cache's back: drop the cached copy
                // (cbo.inval, Zicbom, 32-byte steps = 16 samples)
                for line in [0usize, 16] {
                    let p = unsafe { base.add((start + line) % size) } as usize;
                    unsafe { core::arch::asm!(".insn i 0x0F, 2, x0, 0({0})", in(reg) p) };
                }
                for j in 0..32 {
                    let s = unsafe { base.add((start + j) % size).read_volatile() } as i32;
                    sum += s.unsigned_abs();
                }
            }
            // mean |x| of a sine is 2/pi of its peak
            *o = (sum as f32 / 128.0 / 32768.0) * 1.5708;
        }
    }
}

pub fn hue_for(mode: ColorMode, v: usize, view: &VoiceView) -> u8 {
    match mode {
        ColorMode::Pitch => ((view.meta.semis + 24.0) * (pitch_max() / 48.0)).max(0.0).min(pitch_max()) as u8,
        ColorMode::Voice => ((v * 2) % (pitch_max() as usize + 1)) as u8,
        ColorMode::Mono  => (pitch_max() / 2.0) as u8,
    }
}

struct Geo {
    orbit: bool,
    cx: f32,
    cy: f32,
    r0: f32,
    pps: f32,
    x0: f32,
    span: f32,
    win: f32,
}

impl Geo {
    fn new(style: ViewStyle, w: u32, h: u32, win_s: f32) -> Self {
        let orbit = style == ViewStyle::Orbit;
        let m = w.min(h) as f32; // round 720x720 screen: everything inside the circle
        let x0 = (w as f32 - m) / 2.0 + 0.12 * m;
        Self {
            orbit,
            cx: w as f32 / 2.0,
            cy: h as f32 / 2.0,
            r0: m * 0.33,
            pps: if orbit { m * 0.15 / 24.0 } else { m * 0.40 / 48.0 },
            x0,
            span: m * 0.76,
            win: (win_s * FS).min(DELAYLN_SIZE_SAMPLES as f32 - 64.0).max(1024.0),
        }
    }
    fn frac(&self, d: f32) -> f32 {
        (d / self.win).max(0.0).min(1.0)
    }
    fn angle(&self, d: f32) -> f32 {
        -PI / 2.0 - self.frac(d) * 2.0 * PI
    }
    fn pos(&self, d: f32, semis: f32) -> Point {
        if !self.orbit {
            let x = self.x0 + self.span - self.frac(d) * self.span;
            Point::new(x as i32, (self.cy - semis * self.pps) as i32)
        } else {
            let a = self.angle(d);
            let r = (self.r0 + semis * self.pps).max(8.0);
            Point::new((self.cx + a.cos() * r) as i32, (self.cy + a.sin() * r) as i32)
        }
    }
}

pub fn draw_swarm<D: DrawTarget<Color = HI8>>(
    d: &mut D, voices: &[VoiceView], p: &Params, opts: &Opts,
    wave: Option<&[f32; WAVE_BUCKETS]>, w: u32, h: u32,
) {
    let g = Geo::new(opts.view.style.value, w, h, p.win_s);
    let centre = Point::new(g.cx as i32, g.cy as i32);
    let r0 = g.r0 as i32;
    // angle index of a delay (in samples): 12 o'clock = now, counter-clockwise into the past
    let aidx = |dly: f32| -256 - (g.frac(dly) * 1024.0) as i32;
    const NOW: i32 = -256;

    // Buffer landscape
    if let Some(env) = wave {
        if g.orbit {
            // Needles only: one radial needle per slice of the recording. Its length follows
            // the (auto-gained) level, loud ones get an accent-coloured tip. Needles cost far
            // fewer pixels than outlines and read well even for quiet material.
            let n = WAVE_BUCKETS as i32;
            let rb = r0 * 62 / 100;
            let wh = wave_hue();
            for i in 0..n {
                let a = env[i as usize].min(1.0);
                let ang = NOW + ((2 * i + 1) * 1024) / (2 * n);
                let base = pol(centre, rb, ang);
                let tip = pol(centre, rb + 2 + (a * 42.0) as i32, ang);
                let foot = pol(centre, rb - (a * 24.0) as i32, ang);
                // loop pointer: the lit needle and a short comet tail behind it change colour
                let back = (i - p.pos as i32).rem_euclid(n); // 0 = pointer, 1.. = already passed
                if back == 0 {
                    let tip = pol(centre, rb + 8 + (a * 42.0) as i32, ang);
                    ln(d, foot, base, c(accent(), 9.0));
                    ln(d, base, tip, c(accent(), 15.0));
                } else if back > n - 4 {
                    let k = (n - back) as f32; // 1..3 steps behind the pointer
                    ln(d, foot, base, c(accent(), 6.0 - k));
                    ln(d, base, tip, c(accent(), 12.0 - k * 2.0));
                } else {
                    // one colour only: brightness grows with the level
                    ln(d, foot, base, c(wh, 6.0 + a * 7.0));
                    ln(d, base, tip, c(wh, 8.0 + a * 7.0));
                }
            }
        } else {
            for (i, e) in env.iter().enumerate() {
                let a = e.min(1.0);
                let col = c(wave_hue(), 9.0 + a * 6.0);
                let dly = (i as f32 + 0.5) / WAVE_BUCKETS as f32 * g.win;
                let x = g.pos(dly, 0.0).x;
                let hh = (3.0 + a * h as f32 * 0.07) as i32;
                let y = (g.cy + 0.30 * w.min(h) as f32) as i32;
                ln(d, Point::new(x, y - hh), Point::new(x, y + hh), col);
            }
        }
    }

    // Guides: 'now' and the spawn window
    let (pos_s, spray_s) = (p.position_s, p.spray_s);
    let spawn_a = pos_s * FS;
    let spawn_b = (pos_s + spray_s) * FS;
    if g.orbit {
        // soft-edged spawn arc: three 1-px arcs (one if the arc is long, to keep the pixel count down)
        let a0 = aidx(spawn_a);
        let a1 = aidx(spawn_b).min(a0 - 4);
        let reach = ((ARC_SCALE.load(Ordering::Relaxed) as i32 * 3 + 5) / 10 / 2) * 2; // 2 px, wismut 4 px
        if (a0 - a1) * r0 > 1024 * 70 {
            arc_idx(d, centre, r0, a0, a1, c(accent(), 14.0));
        } else {
            arc_idx(d, centre, r0 - reach, a0, a1, c(accent(), 7.0));
            arc_idx(d, centre, r0, a0, a1, c(accent(), 14.0));
            arc_idx(d, centre, r0 + reach, a0, a1, c(accent(), 7.0));
        }
    } else {
        let top = (g.cy - 24.0 * g.pps) as i32;
        let bot = (g.cy + 24.0 * g.pps) as i32;
        for (dly, i) in [(0.0, 12.0), (spawn_a, 8.0), (spawn_b, 8.0)] {
            let x = g.pos(dly, 0.0).x;
            ln(d, Point::new(x, top), Point::new(x, bot), c(UI, i));
        }
    }


    let glow = opts.view.glow.value as f32;
    let rings = opts.view.rings.value == OnOff::On;
    for (v, view) in voices.iter().enumerate() {
        if !view.active {
            continue;
        }
        let pt = g.pos(view.delay, view.meta.semis);
        let hue = hue_for(opts.view.color.value, v, view);

        // Birth ring: expands and fades over 350 ms
        if rings && view.age_ms < 350 {
            let t = view.age_ms as f32 / 350.0;
            ring(d, pt, 8 + (t * 30.0) as i32, c(hue, 4.0 + 11.0 * (1.0 - t)));
        }

        // Soft particle without alpha, built from cheap shapes: a small filled core,
        // a bright ring and a dim outer ring (a filled bloom would cost ~10x the pixels).
        let r = 4.0 + view.env * glow * 4.0;
        let peak = 8.0 + view.env * 7.0;
        disc(d, pt, ((r * 0.45) as i32).max(1), 1, c(hue, 15.0));
        ring(d, pt, r as i32 + 1, c(hue, peak));
        ring(d, pt, ((r * 1.6) as i32).min(40), c(hue, 4.0 + view.env * 3.0));
    }
}

static mut RING_KEY: (bool, usize) = (false, usize::MAX);

/// Radial selector: the labels turn around the outer edge, the selected one always sits at
/// 6 o'clock. While something was touched, an arc inside the labels shows where the value sits
/// within its range. The second ring (MORE) is white.
pub fn draw_radial_ring<D: DrawTarget<Color = HI8>>(d: &mut D, rm: &crate::radial::Radial, pct: Option<f32>, w: u32, h: u32) {
    let m = w.min(h) as i32;
    let ctr = Point::new(w as i32 / 2, h as i32 / 2);
    let rl = m * 46 / 100;
    let pos = |i: usize, sel: usize, n: i32| -> Point {
        pol(ctr, rl, 256 + ((i as i32 - sel as i32) * 1024) / n)
    };
    // the labels move: wipe them at their old places, otherwise the persistence leaves a smear
    let key = (rm.more, rm.sel);
    unsafe {
        if RING_KEY != key {
            if RING_KEY.1 != usize::MAX {
                let old: &[crate::radial::Entry] = if RING_KEY.0 { &crate::radial::RING2 } else { &crate::radial::RING1 };
                let n = old.len() as i32;
                for i in 0..old.len() {
                    let p = pos(i, RING_KEY.1, n);
                    plate(d, p.x - 23, p.y - 12, 46, 26, HI8::new(0, 0));
                }
            }
            RING_KEY = key;
        }
    }
    let ents = rm.entries();
    let n = ents.len() as i32;
    let (dim, lit) = if rm.more { (c(UI, 12.0), c(UI, 15.0)) } else { (c(UI, 7.0), c(accent(), 15.0)) };
    for (i, e) in ents.iter().enumerate() {
        let sel = i == rm.sel;
        let p = pos(i, rm.sel, n);
        if sel {
            Text::with_alignment(e.label(), Point::new(p.x, p.y + 7), MonoTextStyle::new(&FONT_10X20, lit), Alignment::Center)
                .draw(d).ok();
        } else {
            Text::with_alignment(e.label(), Point::new(p.x, p.y + 5), MonoTextStyle::new(&FONT_9X15, dim), Alignment::Center)
                .draw(d).ok();
        }
    }
    // marker above the selected label (6 o'clock)
    let a = pol(ctr, rl - 32, 256);
    let b = pol(ctr, rl - 20, 256);
    let mcol = if rm.more { c(UI, 15.0) } else { c(accent(), 15.0) };
    ln(d, a, b, mcol);
    if rm.edit {
        ln(d, pol(ctr, rl - 33, 263), pol(ctr, rl - 33, 249), mcol);
    }
    if let Some(p) = pct {
        let a1 = -256 + (p.max(0.0).min(1.0) * 1023.0) as i32;
        if a1 > -250 {
            // value arc: white, 7 px thick (concentric polylines)
            let col = c(UI, if rm.edit { 15.0 } else { 12.0 });
            for k in -3..=3 {
                arc_idx(d, ctr, m * 43 / 100 + k, -256, a1, col);
            }
        }
    }
}

/// Centre text of the radial selector: name, effective value, and the menu setting if it differs.
pub fn draw_radial_centre<D: DrawTarget<Color = HI8>>(d: &mut D, title: &str, value: &str, set: &str, editing: bool, fresh: bool, w: u32, h: u32) {
    let cx = w as i32 / 2;
    let cy = h as i32 / 2;
    if fresh {
        plate(d, cx - 130, cy - 36, 260, 84, HI8::new(0, 0));
    }
    Text::with_alignment(title, Point::new(cx, cy - 14), MonoTextStyle::new(&FONT_9X15, c(UI, 11.0)), Alignment::Center)
        .draw(d).ok();
    let col = if editing { c(accent(), 15.0) } else { c(UI, 15.0) };
    Text::with_alignment(value, Point::new(cx, cy + 12), MonoTextStyle::new(&FONT_10X20, col), Alignment::Center)
        .draw(d).ok();
    if editing {
        let half = 5 * value.len() as i32;
        hline(d, cx - half, cx + half, cy + 19, c(accent(), 13.0));
        hline(d, cx - half, cx + half, cy + 20, c(accent(), 13.0));
    }
    if !set.is_empty() {
        Text::with_alignment(set, Point::new(cx, cy + 38), MonoTextStyle::new(&FONT_7X13, c(UI, 10.0)), Alignment::Center)
            .draw(d).ok();
    }
}
