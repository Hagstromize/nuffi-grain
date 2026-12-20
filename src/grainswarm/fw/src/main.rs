#![no_std]
#![no_main]

use critical_section::Mutex;
use log::{info, error};
use riscv_rt::entry;
use irq::handler;
use core::cell::RefCell;

use micromath::F32Ext;

use tiliqua_fw::*;
use tiliqua_lib::*;
use pac::constants::*;
use tiliqua_lib::calibration::*;

use tiliqua_hal::embedded_graphics::prelude::*;
use tiliqua_lib::color::HI8;
use visual::{Buffer, WAVE_BUCKETS};

use options::*;
use radial::{Radial, Entry};
use swarm::{Params, Swarm, FS};
use hal::pca9635::Pca9635Driver;
use hal::tusb322::TUSB322Driver;
use hal::i2c::{I2cBus, I2cDevice};
use static_cell::StaticCell;
use embassy_sync::blocking_mutex::{Mutex as FlashMutex, raw::NoopRawMutex};
use opts::persistence::*;
use tiliqua_hal::persist::Persist;
use tiliqua_hal::pmod::EurorackPmod;
use core::sync::atomic::{AtomicU32, Ordering};

pub const TICK_PERIOD_MS: u32 = 5;

/// Raw ADC counts per volt (ASQ: +/-1.0 == +/-8.192V, 16 bit).
const COUNTS_PER_V: f32 = 4000.0;

static I2C0_BUS: StaticCell<I2cBus<I2c0>> = StaticCell::new();
type Ui = ui::UI<Encoder0, EurorackPmod0, I2cDevice<'static, I2c0>, Opts>;

/// Touch on in1 (only while unpatched) freezes while held.
const FREEZE_TOUCH_JACK: usize = 1;
/// encoder held this long (ms) and released = randomise (the gateware reboots at 3 s)
const RAND_HOLD_MS: u32 = 1500;
const TOUCH_THRESHOLD: u8 = 150;

/// Milliseconds since start, counted in the tick interrupt (its only writer).
static NOW_MS: AtomicU32 = AtomicU32::new(0);

struct App {
    ui: Ui,
    swarm: Swarm,
    params: Params,
    /// 2^x of the grain length scaling (size CV and spray)
    size_memo: grain::Memo,
    /// CV monitor: is a cable plugged into in1..in3, and the volts (x10) seen there
    cv_patched: [bool; 3],
    cv_v10: [i32; 3],
    /// tap tempo state
    last_tap: u32,
    tap_held: bool,
    sw_run: bool,
    sw_ms: u32,
    loop_t0: u32,
    touch_out: [u8; 4],
    /// encoder button: how long it has been held (ms); a hold of RAND_HOLD_MS..REBOOT_HOLD_MS
    /// randomises on release (from 3 s the gateware returns to the bootloader)
    btn_hold_ms: u32,
    /// a long press ended: drop the click the encoder reports for its release
    swallow_click: u32,
    /// randomise requested by a long press (done in the main loop, which owns the rng)
    rand_req: bool,
}

/// An encoder edit keeps the row under the symbol for this long before CV changes may take it over.
const CV_ROW_HOLD_MS: u32 = 4000;

/// Effective value of a CV target (menu value plus CV), the change that counts as 'moved'
/// (~2 % of the range, at least one display step) and the ring entry it is shown as.
fn cv_effective(t: CvTarget, p: &Params, grain_ms: f32) -> (f32, f32, Entry) {
    match t {
        CvTarget::Off | CvTarget::Density => (p.density_hz, 0.2, Entry::Dens),
        CvTarget::Size => (grain_ms, 37.0, Entry::Size),
        CvTarget::Position => (p.position_s, 0.1, Entry::Pos),
        CvTarget::Spray => (p.spray_s, 0.1, Entry::Spry),
        CvTarget::Pitch => (p.pitch_semis, 1.0, Entry::Ptch),
        CvTarget::Spread => (p.spread_semis, 0.5, Entry::Sprd),
        CvTarget::Reverse => (p.reverse, 0.02, Entry::Rev),
        CvTarget::Mix => (p.mix, 0.02, Entry::Mix),
        CvTarget::Feedback => (p.feedback, 0.02, Entry::Fdbk),
    }
}

/// Text of the effective value (with CV) for the row under the symbol; integers only (no f32
/// formatting: it is large and needs a lot of stack).
fn cv_value_text(e: Entry, p: &Params, grain_ms: f32) -> heapless::String<12> {
    use core::fmt::Write;
    let mut s = heapless::String::<12>::new();
    let pct = |x: f32| (x * 100.0).round() as i32;
    match e {
        Entry::Dens => { let t = (p.density_hz * 10.0).round() as i32; write!(s, "{}.{}/s", t / 10, t % 10).ok(); }
        Entry::Size => { write!(s, "{}ms", grain_ms.round() as i32).ok(); }
        Entry::Pos | Entry::Spry => {
            let x = if e == Entry::Pos { p.position_s } else { p.spray_s };
            let t = (x * 100.0).round() as i32;
            write!(s, "{}.{:02}s", t / 100, t % 100).ok();
        }
        Entry::Ptch => {
            let t = (p.pitch_semis * 10.0).round() as i32;
            write!(s, "{}{}.{}st", if t < 0 { "-" } else { "+" }, t.abs() / 10, t.abs() % 10).ok();
        }
        Entry::Sprd => { let t = (p.spread_semis * 10.0).round() as i32; write!(s, "{}.{}st", t / 10, t % 10).ok(); }
        Entry::Rev => { write!(s, "{}%", pct(p.reverse)).ok(); }
        Entry::Mix => { write!(s, "{}%", pct(p.mix)).ok(); }
        Entry::Fdbk => { write!(s, "{}%", pct(p.feedback)).ok(); }
        _ => {}
    }
    s
}

/// Combine menu options with CV inputs (only for patched jacks).
fn params_from(opts: &Opts, cv: [i32; 4], jack: u8, size_memo: &mut grain::Memo) -> Params {
    let patched = |n: usize| jack & (1 << n) != 0;
    let volts = |n: usize| if patched(n) { cv[n] as f32 / COUNTS_PER_V } else { 0.0 };
    // CV inputs in1..in3 each control ONE target chosen in the menu (CV1..CV3). Only patched
    // jacks count. Density is replaced by the CV (0 V = 0 grains/s, +5 V = 10 grains/s); the
    // others are added to the menu value: size 1 V/oct (multiplies), position/spray +1 V = +1 s,
    // pitch 1 V/oct, spread +1 V = +2 st, reverse/mix +5 V = +100 %, feedback +5 V = 95 %.
    let mut density = opts.swarm.density.value as f32;
    let mut size_oct = 0.0f32;
    let mut position = opts.swarm.position.value as f32 * 0.001;
    let mut spray = opts.swarm.spray.value as f32 * 0.001;
    let mut pitch = opts.pitch.pitch.value as f32;
    let mut spread = opts.pitch.spread.value as f32;
    let mut reverse = opts.pitch.reverse.value as f32 * 0.01;
    let mut mix = opts.mix.mix.value as f32 * 0.01;
    let mut feedback = opts.mix.feedback.value as f32 * 0.01;
    for (n, t) in [opts.midi.cv1.value, opts.midi.cv2.value, opts.midi.cv3.value].into_iter().enumerate() {
        let jack_n = n + 1;
        if !patched(jack_n) { continue; }
        let v = volts(jack_n);
        match t {
            CvTarget::Off => {}
            CvTarget::Density => density = (v * 2.0).max(0.0).min(10.0),   // v0.12.5: max halved (was 4/V, 20/s)
            CvTarget::Size => size_oct += v,
            CvTarget::Position => position += v,
            CvTarget::Spray => spray += v,
            CvTarget::Pitch => pitch += v * 12.0,
            CvTarget::Spread => spread += v * 2.0,
            CvTarget::Reverse => reverse += v * 0.2,
            CvTarget::Mix => mix += v * 0.2,
            CvTarget::Feedback => feedback += v * 0.19,
        }
    }
    let spread = spread.max(0.0).min(24.0);
    // v0.12.6: the spray arc (menu + CV, on any jack) pulls the grain length along
    let spray = spray.max(0.0).min(5.0);
    let size_mul = size_memo.get(size_oct + SPRAY_SIZE_OCT_PER_S * (spray - SPRAY_SIZE_REF_S), |x| 2.0f32.powf(x));
    Params {
        density_hz: density,
        size_ms: opts.swarm.size.value as f32,
        size_mul,
        position_s: position.max(0.0).min(5.0),
        spray_s: spray,
        pitch_semis: pitch.max(-24.0).min(24.0),
        spread_semis: spread,
        quantize: opts.pitch.quantize.value,
        reverse: reverse.max(0.0).min(1.0),
        mix: mix.max(0.0).min(1.0),
        feedback: feedback.max(0.0).min(0.95),
        blur: opts.mix.blur.value as f32 * 0.01,
        freeze: opts.swarm.freeze.value,
        env: opts.swarm.envelope.value as u8,
        win_s: opts.swarm.loop_len.value as f32 * 0.001,
        gate: true, // (no gate input any more)
        pos: 0,
    }
}

fn tick_handler(app: &Mutex<RefCell<App>>) {
    critical_section::with(|cs| {
        let mut app = app.borrow_ref_mut(cs);
        let now = NOW_MS.load(Ordering::Relaxed).wrapping_add(TICK_PERIOD_MS);
        NOW_MS.store(now, Ordering::Relaxed);
        app.ui.update();

        let cv = app.ui.pmod.sample_i();
        let jack = app.ui.pmod.registers.jack().read().bits();
        for n in 0..3 {
            app.cv_patched[n] = jack & (2 << n) != 0;
            app.cv_v10[n] = (cv[n + 1] as f32 / COUNTS_PER_V * 10.0).round() as i32;
        }
        let touch = app.ui.pmod.touch();
        app.ui.touch_led_mask(1 << FREEZE_TOUCH_JACK);
        // tap tempo: touch on out3 (only while unpatched) or the 'tap' menu row; two taps = one loop
        let tap_touch = jack & (1 << 7) == 0 && touch[7] >= TOUCH_THRESHOLD;
        // stopwatch: touching out3 starts it at 0, letting go stops it; that time is the loop length
        if tap_touch && !app.tap_held {
            app.last_tap = now;
            app.sw_run = true;
        }
        if app.sw_run {
            let el = now.wrapping_sub(app.last_tap);
            app.sw_ms = el.min(5400);
            if !tap_touch || el >= 5400 {
                app.sw_run = false;
                if el >= 200 {
                    app.ui.opts.swarm.loop_len.value = el.max(500).min(5400) as u16;
                    app.loop_t0 = now; // the pointer starts a new round here
                }
            }
        }
        app.tap_held = tap_touch;
        app.touch_out = [touch[4], touch[5], touch[6], touch[7]];
        let app = &mut *app;
        let mut params = params_from(&app.ui.opts, cv, jack, &mut app.size_memo);
        if jack & (1 << FREEZE_TOUCH_JACK) == 0 && touch[FREEZE_TOUCH_JACK] >= TOUCH_THRESHOLD {
            params.freeze = true;
        }
        // loop position pointer: one round through the needles per loop length
        let l = (app.ui.opts.swarm.loop_len.value as u32).max(500);
        params.pos = (now.wrapping_sub(app.loop_t0) % l * WAVE_BUCKETS as u32 / l) as u8;
        // encoder long press: held RAND_HOLD_MS or longer (but released before the 3 s bootloader
        // hold) = randomise on release; the release click is swallowed so it does not also grab
        // an entry or toggle a switch
        let btn_down = unsafe { pac::ENCODER0::steal() }.button().read().bits() != 0;
        if btn_down {
            app.btn_hold_ms = app.btn_hold_ms.saturating_add(TICK_PERIOD_MS);
        } else if app.btn_hold_ms > 0 {
            if app.btn_hold_ms >= RAND_HOLD_MS {
                app.rand_req = true;
                app.swallow_click = 100; // ms
            }
            app.btn_hold_ms = 0;
        }
        if app.swallow_click > 0 {
            if app.ui.pend_btn {
                app.ui.pend_btn = false;
                app.swallow_click = 0;
            } else {
                app.swallow_click = app.swallow_click.saturating_sub(TICK_PERIOD_MS);
            }
        }
        app.params = params;
        app.swarm.tick(&params, TICK_PERIOD_MS as f32 * 0.001);
    });
}

#[entry]
fn main() -> ! {
    let peripherals = pac::Peripherals::take().expect("unable to take peripherals");
    let serial = Serial0::new(peripherals.UART0);
    let mut persist = Persist0::new(peripherals.PERSIST_PERIPH);
    let spiflash = SPIFlash0::new(peripherals.SPIFLASH_CTRL, SPIFLASH_BASE, SPIFLASH_SZ_BYTES);

    tiliqua_fw::handlers::logger_init(serial);
    info!("Hello from Tiliqua NUFFI GRAIN v0.13.1!");

    let bootinfo = unsafe { bootinfo::BootInfo::from_addr(BOOTINFO_BASE) }.expect("invalid bootinfo");
    let modeline = bootinfo.modeline.maybe_override_fixed(FIXED_MODELINE, CLOCK_DVI_HZ);
    let mut display = hal::new_framebuffer!(peripherals, modeline.clone());

    let mut i2c1 = I2c1::new(peripherals.I2C1);
    let mut pmod = EurorackPmod0::new(peripherals.PMOD0_PERIPH);
    CalibrationConstants::load_or_default(&mut i2c1, &mut pmod);

    let mut opts = Opts::default();
    let flash = FlashMutex::<NoopRawMutex, _>::new(RefCell::new(spiflash));
    let mut flash_persist_opt = FlashOptionsPersistence::open_partition(
        &flash, bootinfo.manifest.get_option_storage_window(), &mut opts);
    opts.tracker.page.value = Page::Swarm; // the radial selector replaces the page menu
    opts.mix.mix.value = 50; // always start at the default, whatever was saved
    opts.swarm.freeze.value = false; // never start frozen (on an empty buffer)
    visual::write_palette(&mut display, opts.view.palette.value);

    // The bottom USB-C port is unused: switch off the terminations of its controller once.
    // (The TUSB322 shares I2C0 with the LED driver.)
    let i2c0 = I2C0_BUS.init(hal::i2c::bus(I2c0::new(peripherals.I2C0)));
    let mut tusb322 = TUSB322Driver::new(I2cDevice::new(i2c0));
    tusb322.soft_reset().ok();
    tusb322.disable_term().ok();

    let ui = ui::UI::new(opts, TICK_PERIOD_MS, Encoder0::new(peripherals.ENCODER0),
                         Pca9635Driver::new(I2cDevice::new(i2c0)), pmod);
    let mut ui = ui;
    ui.intercept = true;
    let swarm = Swarm::new(peripherals.SWARM_PERIPH);
    let logo = peripherals.LOGO_PERIPH;
    let mut size_memo = grain::Memo::new();
    let params = params_from(&ui.opts, [0; 4], 0, &mut size_memo);
    let mut rng = fastrand::Rng::with_seed(Clint::mtime() as u64 ^ 0x9E37_79B9);
    let app = Mutex::new(RefCell::new(App { ui, swarm, params, size_memo, cv_patched: [false; 3], cv_v10: [0; 3], last_tap: 0, tap_held: false, sw_run: false, sw_ms: 0, loop_t0: 0, touch_out: [0; 4], btn_hold_ms: 0, swallow_click: 0, rand_req: false }));

    let buffer = Buffer::new(peripherals.DELAYLN_PERIPH0);

    handler!(tick_isr = || tick_handler(&app));

    irq::scope(|s| {
        s.register(tick::Interrupt::TICK, tick_isr);
        tick::enable(TICK_PERIOD_MS);

        let hue = visual::UI;
        let mut wave = [0f32; WAVE_BUCKETS];
        let mut last_style = ViewStyle::default();
        let mut last_palette = Palette::default();
        // menu overlay state
        let mut rm = Radial::new();
        // last value changed by hand (shown in the row under the centre symbol); loop length until then
        let mut last_edit = Entry::Loop;
        // CV-driven changes may take over that row (shown with the CV share), but not within 4 s of
        // an encoder edit; per CV slot: the effective value last shown and the target it was for
        let mut last_from_cv = false;
        let mut last_enc_t = 0u32.wrapping_sub(CV_ROW_HOLD_MS);
        let mut cv_base: [Option<(CvTarget, f32)>; 3] = [None; 3];
        // a CV on spray also moves the grain length: watched separately
        let mut spray_size_base: Option<f32> = None;
        let mut row_shown: (heapless::String<8>, heapless::String<12>) = Default::default();
        let mut row_shown_t = 0u32;
        let mut rm_shown: heapless::String<40> = Default::default();
        // frame rate, logged on the debug serial port every 2 s
        let mut frames = 0u32;
        // static centre logo: a video overlay in DVI pixel space. The round screen (720x720) is
        // scanned rotated 'left': logical (x, y) shows at DVI (H-1-y, x); the symbol (132x72
        // logical) is centred, so its window in scan space starts at (H-1-(ly0+149), lx0).
        let logo_ok = modeline.h_active == 720 && modeline.v_active == 720;
        let (lw, lh) = (display.size().width as i32, display.size().height as i32);
        let logo_x0 = (modeline.h_active as i32 - 1 - ((lh - 72) / 2 - 24 + 71)).max(0) as u16;
        let logo_y0 = ((lw - 132) / 2).max(0) as u16;
        logo.origin().write(|w| unsafe { w.x0().bits(logo_x0).y0().bits(logo_y0) });
        let mut logo_on = false;
        let mut logo_set = false;
        let mut logo_scene = 0usize;
        let mut frame_no = 0u32;
        // auto-gain of the signal ring and CV table refresh state
        let mut peak_hold = 0.05f32;
        let mut wave_target = [0f32; WAVE_BUCKETS];
        let mut wave_us_ticks = 0u32;
        let mut cv_shown: [(heapless::String<8>, heapless::String<8>); 3] = Default::default();
        let mut cv_shown_t = [0u32; 3];
        let mut fps_t0 = 0u32;

        loop {
            let w = display.size().width;
            let h = display.size().height;

            let (opts, params, voices, save, wipe, dbg, cvs, grain_ms, touch_out, sw, rand_armed) = critical_section::with(|cs| {
                let mut app = app.borrow_ref_mut(cs);
                let save = app.ui.opts.midi.save.poll();
                let wipe = app.ui.opts.midi.wipe.poll();

                if wipe {
                    app.ui.opts = Opts::default();
                    app.ui.opts.tracker.page.value = Page::Swarm;
                }
                // radial selector: encoder input collected by the UI is applied here
                let (rt, rb) = (core::mem::take(&mut app.ui.pend_ticks), core::mem::take(&mut app.ui.pend_btn));
                rm.input(&mut app.ui.opts, rt, rb, NOW_MS.load(Ordering::Relaxed));
                if rt != 0 && rm.edit {
                    last_edit = rm.current();
                    last_from_cv = false;
                    last_enc_t = NOW_MS.load(Ordering::Relaxed);
                }
                // long press = the same as RAND in the ring
                let action = if core::mem::take(&mut app.rand_req) { Some(Entry::Rand) } else { rm.action.take() };
                match action {
                    Some(Entry::Rand) => {
                        // randomise the sound (all parameters except MIX, envelope without Wau, a palette other than
                        // the current one; the loop length stays). Seeded from the moment
                        // of the press, so every press gives something new.
                        let mut r = fastrand::Rng::with_seed((Clint::mtime() as u64).rotate_left(17) ^ rng.u64(..) ^ 0xC2B2_AE3D_27D4_EB4F);
                        let mut sc = Scene::capture(&app.ui.opts);
                        sc.randomize_b(&mut r, sc.palette);
                        sc.apply(&mut app.ui.opts);
                        app.loop_t0 = NOW_MS.load(Ordering::Relaxed);
                    }
                    Some(Entry::Rset) => {
                        // back to the initial values (defaults)
                        app.ui.opts = Opts::default();
                        app.ui.opts.tracker.page.value = Page::Swarm;
                        app.loop_t0 = NOW_MS.load(Ordering::Relaxed);
                        rm.more = false;
                        rm.sel = 0;
                    }
                    _ => {}
                }
                (app.ui.opts.clone(), app.params, app.swarm.view(), save, wipe,
                 (app.swarm.spawned, app.swarm.active_mask()),
                 (app.cv_patched, app.cv_v10), app.swarm.grain_ms(&app.params), app.touch_out,
                 (app.sw_run, if app.sw_run { app.sw_ms } else { app.ui.opts.swarm.loop_len.value as u32 }),
                 app.btn_hold_ms >= RAND_HOLD_MS)
            });

            if let Some(ref mut fp) = flash_persist_opt {
                if save {
                    if let Err(e) = fp.save_all(&opts) {
                        error!("failed to save options: {e:?}");
                    }
                }
                if wipe {
                    if let Err(e) = fp.erase_all() {
                        error!("failed to erase options: {e:?}");
                    }
                }
            }

            visual::set_screen(w, h);
            if opts.view.palette.value != last_palette {
                visual::write_palette(&mut display, opts.view.palette.value);
                last_palette = opts.view.palette.value;
            }

            if opts.view.style.value != last_style {
                // wipe trails of the previous view
                visual::plate(&mut display, 0, 0, w as i32, h as i32, HI8::new(0, 0));
                last_style = opts.view.style.value;
            }

            if opts.tracker.page.value == Page::Help {
                draw::draw_options(&mut display, &opts, w/2-30, h-100, hue).ok();
                draw::draw_help_page(&mut display, MODULE_DOCSTRING,
                    bootinfo.manifest.help.as_ref(), w, h, opts.help.scroll.value, hue).ok();
                persist.set_persistence(64);
                continue;
            }

            // centre: logo on (video overlay) or off
            let rm_active = rm.active(NOW_MS.load(Ordering::Relaxed));
            let want_logo = logo_ok && opts.view.centre.value == Centre::Logo && !rm_active;
            let env_now = opts.swarm.envelope.value as usize;
            // the centre shows the scene's Greek letter: Phi for scene A, Psi for scene B
            if !logo_set || want_logo != logo_on || env_now != logo_scene {
                logo.flags().write(|w| unsafe {
                    w.enable().bit(want_logo).color().bits(visual::LOGO_HUE).intensity().bits(visual::LOGO_INTENSITY)
                        .glyph().bits(opts.swarm.envelope.value as u8)
                });
                logo_on = want_logo;
                logo_scene = env_now;
                logo_set = true;
            }

            persist.set_persistence(opts.view.trail.value);
            frame_no = frame_no.wrapping_add(1);
            let wave_ref = if opts.view.wave.value == OnOff::On {
                // Reading the buffer from PSRAM is slow: measure every 3rd frame, normalise with a
                // slowly falling peak so the ring uses its full range even for quiet input, then
                // ease the displayed needles towards the target every frame (fast rise, slower
                // fall) so they do not jump between measurements.
                if frame_no % 3 == 1 {
                    let t0 = Clint::mtime();
                    buffer.envelope(&mut wave_target, (params.win_s * FS) as usize);
                    wave_us_ticks = Clint::mtime().wrapping_sub(t0) as u32;
                    let peak = wave_target.iter().cloned().fold(0.0f32, f32::max);
                    peak_hold = peak.max(peak_hold * 0.97).max(0.04);
                    for e in wave_target.iter_mut() {
                        *e = (*e / peak_hold).min(1.0).sqrt();
                    }
                }
                for (cur, tgt) in wave.iter_mut().zip(wave_target.iter()) {
                    *cur += (*tgt - *cur) * if *tgt > *cur { 0.5 } else { 0.2 };
                }
                Some(&wave)
            } else {
                None
            };
            visual::draw_swarm(&mut display, &voices, &params, &opts, wave_ref, w, h);

            // Radial selector (labels around the edge) + centre text while something was touched.
            let now = NOW_MS.load(Ordering::Relaxed);
            let ent = rm.current();
            let ropt = ent.opt_ref(&opts);
            let pct = if rm_active { ropt.map(|o| o.percent()) } else { None };
            // standby: no labels, only the logo; a touch of the encoder brings the ring back
            if rm_active {
                visual::draw_radial_ring(&mut display, &rm, pct, w, h);
            }
            if rm_active {
                use core::fmt::Write;
                let setv = ropt.map(|o| o.value()).unwrap_or_default();
                let mut val = heapless::String::<24>::new();
                let mut set = heapless::String::<24>::new();
                match ent {
                    Entry::Dens => {
                        let t = (params.density_hz * 10.0).round() as i32;
                        write!(val, "{}.{}/s", t / 10, t % 10).ok();
                        if (params.density_hz - opts.swarm.density.value as f32).abs() >= 0.05 {
                            write!(set, "set {}", setv).ok();
                        }
                    }
                    Entry::Size => {
                        write!(val, "{}ms", grain_ms.round() as i32).ok();
                        if (grain_ms - opts.swarm.size.value as f32).abs() >= 1.0 {
                            write!(set, "set {}", setv).ok();
                        }
                    }
                    Entry::Sprd => {
                        let t = (params.spread_semis * 10.0).round() as i32;
                        write!(val, "{}.{}st", t / 10, t % 10).ok();
                        if (params.spread_semis - opts.pitch.spread.value as f32).abs() >= 0.05 {
                            write!(set, "set {}st", setv).ok();
                        }
                    }
                    Entry::Spry => {
                        let t = (params.spray_s * 100.0).round() as i32;
                        write!(val, "{}.{:02}s", t / 100, t % 100).ok();
                        if (params.spray_s * 1000.0 - opts.swarm.spray.value as f32).abs() >= 5.0 {
                            write!(set, "set {}", setv).ok();
                        }
                    }
                    Entry::More | Entry::Back | Entry::Help => { val.push_str("press").ok(); }
                    _ => { write!(val, "{}", setv).ok(); }
                }
                let mut key = heapless::String::<40>::new();
                write!(key, "{}|{}|{}|{}", ent.title(), val, set, rm.edit as u8).ok();
                let fresh = key != rm_shown;
                rm_shown = key;
                visual::draw_radial_centre(&mut display, ent.title(), &val, &set, rm.edit, fresh, w, h);
            } else {
                rm_shown.clear();
            }
            visual::draw_status(&mut display, params.freeze, rand_armed, w, h);

            // CV monitor in the middle of the ring: received volts, target, current target value.
            // The text is redrawn every 2nd frame; a changed value is only taken over 4x per second
            // (each take-over needs a black plate, which is expensive).
            if frame_no % 2 == 0 {
                use core::fmt::Write;
                let (patched, v10) = cvs;
                let targets = [opts.midi.cv1.value, opts.midi.cv2.value, opts.midi.cv3.value];
                let mut rows: [visual::CvRow; 3] = [
                    visual::CvRow { label: "in1", name: targets[0].short(), volts: Default::default(), value: Default::default() },
                    visual::CvRow { label: "in2", name: targets[1].short(), volts: Default::default(), value: Default::default() },
                    visual::CvRow { label: "in3", name: targets[2].short(), volts: Default::default(), value: Default::default() },
                ];
                let mut fresh = [false; 3];
                for n in 0..3 {
                    // row n shows jack in(n+1) and the effective value of its target
                    let src = n;
                    let mut vs = heapless::String::<8>::new();
                    if patched[src] {
                        let a = v10[src].abs();
                        write!(vs, "{:>6}", format_args!("{}{}.{}", if v10[src] < 0 { '-' } else { '+' }, a / 10, a % 10)).ok();
                    } else {
                        vs.push_str("   ---").ok();
                    }
                    let mut val = heapless::String::<8>::new();
                    let pct = |x: f32| (x * 100.0).round() as i32;
                    match targets[n] {
                        CvTarget::Off => { val.push_str("   ---").ok(); }
                        CvTarget::Density => {
                            let t = (params.density_hz * 10.0).round() as i32;
                            write!(val, "{:>6}", format_args!("{}.{}/s", t / 10, t % 10)).ok();
                        }
                        CvTarget::Size => { write!(val, "{:>6}", format_args!("{}ms", grain_ms.round() as i32)).ok(); }
                        CvTarget::Position => {
                            let t = (params.position_s * 100.0).round() as i32;
                            write!(val, "{:>6}", format_args!("{}.{:02}s", t / 100, t % 100)).ok();
                        }
                        CvTarget::Spray => {
                            let t = (params.spray_s * 100.0).round() as i32;
                            write!(val, "{:>6}", format_args!("{}.{:02}s", t / 100, t % 100)).ok();
                        }
                        CvTarget::Pitch => {
                            let t = (params.pitch_semis * 10.0).round() as i32;
                            write!(val, "{:>6}", format_args!("{}.{}st", t / 10, (t % 10).abs())).ok();
                        }
                        CvTarget::Spread => {
                            let t = (params.spread_semis * 10.0).round() as i32;
                            write!(val, "{:>6}", format_args!("{}.{}st", t / 10, t % 10)).ok();
                        }
                        CvTarget::Reverse => { write!(val, "{:>6}", format_args!("{}%", pct(params.reverse))).ok(); }
                        CvTarget::Mix => { write!(val, "{:>6}", format_args!("{}%", pct(params.mix))).ok(); }
                        CvTarget::Feedback => { write!(val, "{:>6}", format_args!("{}%", pct(params.feedback))).ok(); }
                    }
                    if (vs != cv_shown[n].0 || val != cv_shown[n].1) && now.wrapping_sub(cv_shown_t[n]) >= 250 {
                        cv_shown[n] = (vs, val);
                        cv_shown_t[n] = now;
                        fresh[n] = true;
                    }
                    rows[n].volts = cv_shown[n].0.clone();
                    rows[n].value = cv_shown[n].1.clone();
                }
                if opts.view.centre.value == Centre::Cv && !rm_active {
                    visual::draw_cv_table(&mut display, &rows, &fresh, w, h);
                }
                // CV-driven changes: a patched CV slot whose target moved by more than its threshold
                // since it was last shown becomes the 'last changed' value (hysteresis: the base only
                // moves when the row is taken over, so noise below the threshold never flickers)
                let targets = [opts.midi.cv1.value, opts.midi.cv2.value, opts.midi.cv3.value];
                let spray_cv = (0..3).any(|n| cvs.0[n] && targets[n] == CvTarget::Spray);
                if now.wrapping_sub(last_enc_t) < CV_ROW_HOLD_MS {
                    // while a hand edit owns the row, keep the bases current: only changes after the
                    // hold count (no second display of a value that moved because of the hand edit,
                    // e.g. SIZE following a SPRY turn)
                    for n in 0..3 {
                        cv_base[n] = if cvs.0[n] && targets[n] != CvTarget::Off {
                            Some((targets[n], cv_effective(targets[n], &params, grain_ms).0))
                        } else { None };
                    }
                    spray_size_base = if spray_cv { Some(grain_ms) } else { None };
                } else {
                    for n in 0..3 {
                        let t = targets[n];
                        if !cvs.0[n] || t == CvTarget::Off {
                            cv_base[n] = None;
                            continue;
                        }
                        let (x, thr, ent) = cv_effective(t, &params, grain_ms);
                        let moved = match cv_base[n] {
                            Some((bt, bx)) if bt == t => (x - bx).abs() > thr,
                            _ => true,
                        };
                        if moved {
                            cv_base[n] = Some((t, x));
                            last_edit = ent;
                            last_from_cv = true;
                        }
                    }
                    // a CV on spray also moves the grain length: that counts as a change of SIZE too
                    if spray_cv {
                        let (x, thr, ent) = cv_effective(CvTarget::Size, &params, grain_ms);
                        if spray_size_base.map_or(true, |b| (x - b).abs() > thr) {
                            spray_size_base = Some(x);
                            last_edit = ent;
                            last_from_cv = true;
                        }
                    } else {
                        spray_size_base = None;
                    }
                }
                // row under the symbol: the last value changed by hand (or by CV); the stopwatch while out3 is touched
                let mut sv = heapless::String::<8>::new();
                let ms = sw.1;
                write!(sv, "{:>6}", format_args!("{}.{:02}s", ms / 1000, (ms % 1000) / 10)).ok();
                let mut name = heapless::String::<8>::new();
                let mut val = heapless::String::<12>::new();
                if sw.0 {
                    name.push_str("loop").ok();
                    val.push_str(sv.trim()).ok();
                } else {
                    for ch in last_edit.label().chars() { name.push(ch.to_ascii_lowercase()).ok(); }
                    if last_from_cv {
                        val = cv_value_text(last_edit, &params, grain_ms);
                    } else if let Some(o) = last_edit.opt_ref(&opts) {
                        val.push_str(o.value().trim()).ok();
                    }
                }
                let mut row_fresh = false;
                if (name != row_shown.0 || val != row_shown.1) && now.wrapping_sub(row_shown_t) >= 250 {
                    row_shown = (name, val);
                    row_shown_t = now;
                    row_fresh = true;
                }
                if opts.view.centre.value == Centre::Logo || !rm_active {
                    let y = if opts.view.centre.value == Centre::Logo { h as i32 / 2 + 54 } else { h as i32 / 2 - 16 + 16 * 3 };
                    visual::draw_last_row(&mut display, &row_shown.0, &row_shown.1, sw.0, row_fresh, y, w);
                }
            }

            frames += 1;
            if now.wrapping_sub(fps_t0) >= 2000 {
                let ms = now.wrapping_sub(fps_t0).max(1);
                // integers only: f32 formatting is large and needs a lot of stack (16 KB total)
                info!("ring {}/1000 read {}ticks | fps {}.{} | spawned {} | active {} | freeze {} | density {}/10s size {}ms | loop {}ms | touch {} {} {} {} | patched {}{}{} v10 {} {} {} | spray {}ms",
                      (peak_hold * 1000.0) as u32, wave_us_ticks,
                      frames * 1000 / ms, (frames * 10000 / ms) % 10, dbg.0, dbg.1.count_ones(), params.freeze as u8,
                      (params.density_hz * 10.0) as u32, params.size_ms as u32,
                      (params.win_s * 1000.0) as u32,
                      touch_out[0], touch_out[1], touch_out[2], touch_out[3],
                      cvs.0[0] as u8, cvs.0[1] as u8, cvs.0[2] as u8, cvs.1[0], cvs.1[1], cvs.1[2], (params.spray_s * 1000.0) as u32);
                frames = 0;
                fps_t0 = now;
            }
        }
    })
}
