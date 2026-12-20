//! Radial option selector: the entries run around the outer edge of the round screen.
//! Turn the encoder = move the selection, press = grab (turn changes the value, press again
//! lets go). `MORE` opens a second ring with the rarely used options.

use opts::OptionTrait;
use crate::options::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Dens, Size, Pos, Spry, Loop, Ptch, Sprd, Quan, Rev, Mix, Fdbk, Blur, More,
    Env, Frz, Rand, Rset, Styl, Palt, Ring, Wave, Colr, Cntr, Tral, Glow, Cv1, Cv2, Cv3, Save, Wipe, Help, Back,
}

// v0.12.8: SIZE and BLUR right after ENV; the rest keeps its order, MORE stays last (BACK in
// RING2 returns to RING1.len() - 1, RSET to index 0 = ENV)
pub const RING1: [Entry; 12] = [
    Entry::Env, Entry::Size, Entry::Blur, Entry::Dens, Entry::Pos, Entry::Spry,
    Entry::Sprd, Entry::Quan, Entry::Rev, Entry::Mix, Entry::Fdbk, Entry::More,
];
pub const RING2: [Entry; 20] = [
    Entry::Ptch, Entry::Loop, Entry::Frz, Entry::Rand, Entry::Rset, Entry::Styl, Entry::Palt,
    Entry::Ring, Entry::Wave, Entry::Colr, Entry::Cntr, Entry::Tral, Entry::Glow, Entry::Cv1, Entry::Cv2, Entry::Cv3,
    Entry::Save, Entry::Wipe, Entry::Help, Entry::Back,
];

impl Entry {
    pub fn label(self) -> &'static str {
        match self {
            Entry::Dens => "DENS", Entry::Size => "SIZE", Entry::Pos => "POS", Entry::Spry => "SPRY",
            Entry::Loop => "LOOP", Entry::Ptch => "PTCH", Entry::Sprd => "SPRD", Entry::Quan => "QUAN",
            Entry::Rev => "REV", Entry::Mix => "MIX", Entry::Fdbk => "FDBK", Entry::Blur => "BLUR", Entry::More => "MORE",
            Entry::Env => "ENV", Entry::Frz => "FRZ", Entry::Rand => "RAND", Entry::Rset => "RSET",
            Entry::Styl => "STYL", Entry::Palt => "PALT", Entry::Ring => "RING",
            Entry::Wave => "WAVE", Entry::Colr => "COLR", Entry::Cntr => "CNTR", Entry::Tral => "TRAL",
            Entry::Glow => "GLOW", Entry::Cv1 => "CV1", Entry::Cv2 => "CV2", Entry::Cv3 => "CV3", Entry::Save => "SAVE",
            Entry::Wipe => "WIPE", Entry::Help => "HELP", Entry::Back => "BACK",
        }
    }

    /// Long name for the centre.
    pub fn title(self) -> &'static str {
        match self {
            Entry::Dens => "density", Entry::Size => "size", Entry::Pos => "position", Entry::Spry => "spray",
            Entry::Loop => "loop length", Entry::Ptch => "pitch", Entry::Sprd => "spread", Entry::Quan => "quantize",
            Entry::Rev => "reverse", Entry::Mix => "mix", Entry::Fdbk => "feedback", Entry::Blur => "blur", Entry::More => "more...",
            Entry::Env => "envelope", Entry::Frz => "freeze", Entry::Rand => "randomise", Entry::Rset => "reset all",
            Entry::Styl => "style", Entry::Palt => "palette", Entry::Ring => "rings",
            Entry::Wave => "needles", Entry::Colr => "colour", Entry::Cntr => "centre", Entry::Tral => "trail",
            Entry::Glow => "glow", Entry::Cv1 => "in1 controls", Entry::Cv2 => "in2 controls", Entry::Cv3 => "in3 controls", Entry::Save => "save",
            Entry::Wipe => "wipe", Entry::Help => "help", Entry::Back => "back",
        }
    }

    /// Numeric entries step 3x per encoder tick while a value is grabbed (fewer turns per sweep);
    /// choice lists (palette, quantize, ...) keep one entry per tick.
    /// Internal steps per encoder tick: density (1 grain/s) and spray (0.5 s) move one step,
    /// the other numeric entries 3, choice lists 1.
    pub fn tick_mul(self) -> i32 {
        match self {
            Entry::Dens | Entry::Spry => 1,
            e if e.is_numeric() => 3,
            _ => 1,
        }
    }

    pub fn is_numeric(self) -> bool {
        matches!(self, Entry::Dens | Entry::Size | Entry::Pos | Entry::Spry | Entry::Loop | Entry::Ptch | Entry::Sprd
            | Entry::Rev | Entry::Mix | Entry::Fdbk | Entry::Blur | Entry::Tral | Entry::Glow)
    }

    pub fn opt_ref<'a>(self, o: &'a Opts) -> Option<&'a dyn OptionTrait> {
        Some(match self {
            Entry::Dens => &o.swarm.density as &dyn OptionTrait,
            Entry::Size => &o.swarm.size, Entry::Pos => &o.swarm.position, Entry::Spry => &o.swarm.spray,
            Entry::Loop => &o.swarm.loop_len, Entry::Ptch => &o.pitch.pitch, Entry::Sprd => &o.pitch.spread,
            Entry::Quan => &o.pitch.quantize, Entry::Rev => &o.pitch.reverse, Entry::Mix => &o.mix.mix,
            Entry::Fdbk => &o.mix.feedback, Entry::Blur => &o.mix.blur, Entry::Env => &o.swarm.envelope,
            Entry::Frz => &o.swarm.freeze,
            Entry::Styl => &o.view.style, Entry::Palt => &o.view.palette, Entry::Ring => &o.view.rings,
            Entry::Wave => &o.view.wave, Entry::Colr => &o.view.color, Entry::Cntr => &o.view.centre,
            Entry::Tral => &o.view.trail, Entry::Glow => &o.view.glow,
            Entry::Cv1 => &o.midi.cv1, Entry::Cv2 => &o.midi.cv2, Entry::Cv3 => &o.midi.cv3,
            Entry::Save => &o.midi.save, Entry::Wipe => &o.midi.wipe,
            Entry::More | Entry::Help | Entry::Back | Entry::Rand | Entry::Rset => return None,
        })
    }

    pub fn opt_mut<'a>(self, o: &'a mut Opts) -> Option<&'a mut dyn OptionTrait> {
        Some(match self {
            Entry::Dens => &mut o.swarm.density as &mut dyn OptionTrait,
            Entry::Size => &mut o.swarm.size, Entry::Pos => &mut o.swarm.position, Entry::Spry => &mut o.swarm.spray,
            Entry::Loop => &mut o.swarm.loop_len, Entry::Ptch => &mut o.pitch.pitch, Entry::Sprd => &mut o.pitch.spread,
            Entry::Quan => &mut o.pitch.quantize, Entry::Rev => &mut o.pitch.reverse, Entry::Mix => &mut o.mix.mix,
            Entry::Fdbk => &mut o.mix.feedback, Entry::Blur => &mut o.mix.blur, Entry::Env => &mut o.swarm.envelope,
            Entry::Frz => &mut o.swarm.freeze,
            Entry::Styl => &mut o.view.style, Entry::Palt => &mut o.view.palette, Entry::Ring => &mut o.view.rings,
            Entry::Wave => &mut o.view.wave, Entry::Colr => &mut o.view.color, Entry::Cntr => &mut o.view.centre,
            Entry::Tral => &mut o.view.trail, Entry::Glow => &mut o.view.glow,
            Entry::Cv1 => &mut o.midi.cv1, Entry::Cv2 => &mut o.midi.cv2, Entry::Cv3 => &mut o.midi.cv3,
            Entry::Save => &mut o.midi.save, Entry::Wipe => &mut o.midi.wipe,
            Entry::More | Entry::Help | Entry::Back | Entry::Rand | Entry::Rset => return None,
        })
    }
}

/// How long (ms) the centre keeps showing the value after the last turn / press.
pub const SHOW_MS: u32 = 4000;

pub struct Radial {
    pub more: bool,
    pub sel: usize,
    pub edit: bool,
    pub last: u32,
    /// RAND / RSET pressed: the main loop does the work (it owns the scenes)
    pub action: Option<Entry>,
}

impl Radial {
    pub const fn new() -> Self {
        Self { more: false, sel: 0, edit: false, last: 0u32.wrapping_sub(SHOW_MS), action: None }
    }

    pub fn entries(&self) -> &'static [Entry] {
        if self.more { &RING2 } else { &RING1 }
    }

    pub fn current(&self) -> Entry {
        self.entries()[self.sel.min(self.entries().len() - 1)]
    }

    /// Centre text is shown while something was touched recently or a value is grabbed.
    pub fn active(&self, now: u32) -> bool {
        self.edit || now.wrapping_sub(self.last) < SHOW_MS
    }

    /// Apply encoder input.
    pub fn input(&mut self, opts: &mut Opts, ticks: i32, btn: bool, now: u32) {
        if ticks == 0 && !btn {
            return;
        }
        self.last = now;
        if opts.tracker.page.value == Page::Help {
            if btn {
                opts.tracker.page.value = Page::Swarm;
            }
            return;
        }
        if self.edit {
            let mul = self.current().tick_mul();
            if let Some(o) = self.current().opt_mut(opts) {
                for _ in 0..(ticks.max(0) * mul) { o.tick_up(); }
                for _ in 0..((-ticks).max(0) * mul) { o.tick_down(); }
            }
            if btn {
                self.edit = false;
            }
            return;
        }
        let n = self.entries().len() as i32;
        self.sel = (self.sel as i32 + ticks).rem_euclid(n) as usize;
        if btn {
            match self.current() {
                Entry::More => { self.more = true; self.sel = 0; }
                Entry::Back => { self.more = false; self.sel = RING1.len() - 1; }
                Entry::Help => { opts.tracker.page.value = Page::Help; }
                e @ (Entry::Rand | Entry::Rset) => { self.action = Some(e); }
                e => {
                    if let Some(o) = e.opt_mut(opts) {
                        if !o.button_press() {
                            self.edit = true;
                        }
                    }
                }
            }
        }
    }
}
