use opts::*;
use strum_macros::{EnumIter, IntoStaticStr};
use serde_derive::{Serialize, Deserialize};
use crate::grain;

/// The effective spray (menu value + CV, 0..5 s) also sets the grain length: SIZE is scaled by
/// 2^(SPRAY_SIZE_OCT_PER_S * (spray - SPRAY_SIZE_REF_S)). 0.4 octave per second of spray, i.e. the
/// old in3 scaling (1 V = 1 s of spray = 0.4 octave); at the factory spray (0.5 s) SIZE is unchanged.
pub const SPRAY_SIZE_OCT_PER_S: f32 = 0.4;
pub const SPRAY_SIZE_REF_S: f32 = 0.5;
const N_VOICES: u32 = crate::pac::constants::N_VOICES as u32;

#[derive(Default, Clone, Copy, PartialEq, Eq, EnumIter, IntoStaticStr, Serialize, Deserialize)]
#[strum(serialize_all = "SCREAMING-KEBAB-CASE")]
pub enum Page {
    #[default]
    Help,
    Swarm,
    Pitch,
    Mix,
    View,
    Midi,
}

/// Grain envelope shape (order must match envshapes.NAMES in the gateware ROM and the glyphs).
/// v0.12.9: "sine" was dropped and "puppet" (monkey-puppet profile, easter egg) added at the end;
/// "wau" (two barks, v0.12.0) is shown as "schniep". The saved option uses a new key (see
/// EnvShapeV129 below), so a value saved by an older version is not read back on the new order.
#[derive(Default, Clone, Copy, PartialEq, Eq, EnumIter, IntoStaticStr, Serialize, Deserialize)]
#[strum(serialize_all = "kebab-case")]
pub enum EnvShape {
    #[default]
    Hann,
    Triangle,
    Plateau,
    Gauss,
    Expodec,
    Rexpodec,
    /// shown as "schniep" in the menu (Seb, v0.12.2)
    #[strum(to_string = "schniep")]
    Wau,
    /// easter egg (v0.12.9): the side view of the monkey-puppet meme
    Puppet,
}

/// The envelope option's type name is part of its storage key: this alias gives the reordered
/// envelope (v0.12.9) a new key, so an old saved index (where 1 was "sine") falls back to the
/// default (hann) instead of being read as a different shape.
pub type EnvShapeV129 = EnvShape;

/// What a CV input (in1..in3) controls: one target per input.
#[derive(Default, Clone, Copy, PartialEq, Eq, EnumIter, IntoStaticStr, Serialize, Deserialize)]
#[strum(serialize_all = "kebab-case")]
pub enum CvTarget {
    Off,
    #[default]
    Density,
    Size,
    Position,
    Spray,
    Pitch,
    Spread,
    Reverse,
    Mix,
    Feedback,
}

impl CvTarget {
    /// 4-letter label for the CV table.
    pub fn short(self) -> &'static str {
        match self {
            CvTarget::Off => "off", CvTarget::Density => "dens", CvTarget::Size => "size",
            CvTarget::Position => "pos", CvTarget::Spray => "spry", CvTarget::Pitch => "ptch",
            CvTarget::Spread => "sprd", CvTarget::Reverse => "rev", CvTarget::Mix => "mix",
            CvTarget::Feedback => "fdbk",
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, EnumIter, IntoStaticStr, Serialize, Deserialize)]
#[strum(serialize_all = "kebab-case")]
pub enum Quantize {
    Free,
    Semi,
    #[default]
    Fifths,
    Octaves,
    Major,
    Minor,
}

impl Quantize {
    /// Snap a pitch offset (in semitones) to this scale.
    pub fn snap(self, semis: f32) -> f32 {
        let set: &[i32] = match self {
            Quantize::Free => return semis,
            Quantize::Semi => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            Quantize::Fifths => &[0, 7],
            Quantize::Octaves => &[0],
            Quantize::Major => &[0, 4, 7],
            Quantize::Minor => &[0, 3, 7],
        };
        let r = micromath::F32Ext::round(semis) as i32;
        let oct = r.div_euclid(12);
        let pc = r.rem_euclid(12);
        let mut best = set[0];
        let mut best_d = 99;
        for &s in set.iter().chain([12].iter()) {
            let d = (pc - s).abs();
            if d < best_d {
                best_d = d;
                best = s;
            }
        }
        (oct * 12 + best) as f32
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, EnumIter, IntoStaticStr, Serialize, Deserialize)]
#[strum(serialize_all = "kebab-case")]
pub enum ViewStyle {
    #[default]
    Orbit,
    Field,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, EnumIter, IntoStaticStr, Serialize, Deserialize)]
#[strum(serialize_all = "kebab-case")]
pub enum OnOff {
    Off,
    #[default]
    On,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, EnumIter, IntoStaticStr, Serialize, Deserialize)]
#[strum(serialize_all = "kebab-case")]
pub enum Palette {
    Aurora,
    Cobalt,
    #[default]
    Coral,
    Wismut,
    Ember,
    Phosphor,
}

/// What is shown in the middle of the ring: the logo (drawn by the video hardware, static) or
/// the CV monitor.
#[derive(Default, Clone, Copy, PartialEq, Eq, EnumIter, IntoStaticStr, Serialize, Deserialize)]
#[strum(serialize_all = "kebab-case")]
pub enum Centre {
    #[default]
    Logo,
    Cv,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, EnumIter, IntoStaticStr, Serialize, Deserialize)]
#[strum(serialize_all = "kebab-case")]
pub enum ColorMode {
    #[default]
    Pitch,
    Voice,
    Mono,
}

/// Like [`EnvShapeV129`]: "pan" was dropped, so the option gets a new storage key.
pub type ColorModeMono = ColorMode;

int_params!(ScrollParams<u8>    { step: 1,  min: 0,   max: 60 });
// grains per second (v0.11.2: whole grains/s; the type was renamed from DensityParams so that
// values saved by older versions in tenths of a grain/s are not read back on the new scale)
int_params!(RateParams<u16>     { step: 1,  min: 1,   max: 20, format: IntFormat::Scaled { divisor: 1, precision: 0, suffix: "/s" } });
int_params!(SizeParams<u16>     { step: 10, min: 150, max: 2000, format: IntFormat::Scaled { divisor: 1, precision: 0, suffix: "ms" } });
int_params!(PositionParams<u16> { step: 50, min: 0,   max: 4500, format: IntFormat::Scaled { divisor: 1000, precision: 2, suffix: "s" } });
// spray in ms, 0.5 s steps (v0.11.2: renamed from SprayParams so that old off-grid saved values are dropped)
int_params!(SprayStepParams<u16> { step: 500, min: 0, max: 4000, format: IntFormat::Scaled { divisor: 1000, precision: 2, suffix: "s" } });
// loop window: how far back (seconds) the grains may read; matches the length of your loop
int_params!(LoopParams<u16>     { step: 10, min: 500, max: 5400, format: IntFormat::Scaled { divisor: 1000, precision: 2, suffix: "s" } });
int_params!(PercentParams<u8>   { step: 5,  min: 0,   max: 100, format: IntFormat::Scaled { divisor: 1, precision: 0, suffix: "%" } });
int_params!(FeedbackParams<u8>  { step: 5,  min: 0,   max: 95, format: IntFormat::Scaled { divisor: 1, precision: 0, suffix: "%" } });
int_params!(SemiParams<i8>      { step: 1,  min: -24, max: 24 });
int_params!(SpreadParams<u8>    { step: 1,  min: 0,   max: 24 });
int_params!(TrailParams<u8>     { step: 1,  min: 1,   max: 80 });
int_params!(GlowParams<u8>      { step: 1,  min: 1,   max: 8 });

button_params!(ToggleButtonParams { mode: ButtonMode::Toggle });
button_params!(OneShotButtonParams { mode: ButtonMode::OneShot });

#[derive(OptionPage, Clone)]
pub struct HelpOpts {
    #[option(0)]
    pub scroll: IntOption<ScrollParams>,
}

#[derive(OptionPage, Clone)]
pub struct SwarmOpts {
    #[option(1)]
    pub density: IntOption<RateParams>,
    #[option(180)]
    pub size: IntOption<SizeParams>,
    #[option(400)]
    pub position: IntOption<PositionParams>,
    #[option(500)]
    pub spray: IntOption<SprayStepParams>,
    /// loop window length: grains never read further back than this
    #[option(5400)]
    pub loop_len: IntOption<LoopParams>,
    #[option(false)]
    pub freeze: ButtonOption<ToggleButtonParams>,
    /// grain envelope shape
    #[option]
    pub envelope: EnumOption<EnvShapeV129>,
}

#[derive(OptionPage, Clone)]
pub struct PitchOpts {
    #[option(0)]
    pub pitch: IntOption<SemiParams>,
    #[option(0)]
    pub spread: IntOption<SpreadParams>,
    #[option]
    pub quantize: EnumOption<Quantize>,
    #[option(0)]
    pub reverse: IntOption<PercentParams>,
}

#[derive(OptionPage, Clone)]
pub struct MixOpts {
    #[option(50)]
    pub mix: IntOption<PercentParams>,
    #[option(20)]
    pub feedback: IntOption<FeedbackParams>,
    /// reverb smear behind the swarm (send amount)
    #[option(0)]
    pub blur: IntOption<PercentParams>,
}

#[derive(OptionPage, Clone)]
pub struct ViewOpts {
    #[option]
    pub style: EnumOption<ViewStyle>,
    #[option]
    pub palette: EnumOption<Palette>,
    #[option]
    pub rings: EnumOption<OnOff>,
    #[option]
    pub wave: EnumOption<OnOff>,
    #[option]
    pub color: EnumOption<ColorModeMono>,
    #[option]
    pub centre: EnumOption<Centre>,
    #[option(64)]
    pub trail: IntOption<TrailParams>,
    #[option(4)]
    pub glow: IntOption<GlowParams>,
}

#[derive(OptionPage, Clone)]
pub struct MidiOpts {
    #[option(CvTarget::Density)]
    pub cv1: EnumOption<CvTarget>,
    #[option(CvTarget::Spread)]
    pub cv2: EnumOption<CvTarget>,
    #[option(CvTarget::Spray)]
    pub cv3: EnumOption<CvTarget>,
    #[option(false)]
    pub save: ButtonOption<OneShotButtonParams>,
    #[option(false)]
    pub wipe: ButtonOption<OneShotButtonParams>,
}

#[derive(Options, Clone)]
pub struct Opts {
    pub tracker: ScreenTracker<Page>,
    #[page(Page::Help)]
    pub help: HelpOpts,
    #[page(Page::Swarm)]
    pub swarm: SwarmOpts,
    #[page(Page::Pitch)]
    pub pitch: PitchOpts,
    #[page(Page::Mix)]
    pub mix: MixOpts,
    #[page(Page::View)]
    pub view: ViewOpts,
    #[page(Page::Midi)]
    pub midi: MidiOpts,
}

/// One scene: everything that sounds different between A, B and C (kept in RAM; the live
/// values are the menu options, switching copies them in and out).
#[derive(Clone, Copy)]
pub struct Scene {
    density: u16, size: u16, position: u16, spray: u16, loop_len: u16,
    pitch: i8, spread: u8, quantize: Quantize, reverse: u8,
    feedback: u8, blur: u8,
    pub palette: Palette,
    pub env: EnvShape,
}

impl Scene {
    /// The randomiser (long encoder press, RAND): random playable values, a random envelope
    /// without hard edges and a random palette (never `avoid`, the current one).
    pub fn randomize_b(&mut self, r: &mut fastrand::Rng, avoid: Palette) {
        self.randomize(r);
        // never the easter eggs schniep (wau) or puppet: only chosen by hand
        // never the easter eggs schniep (wau) or puppet
        self.env = [EnvShape::Hann, EnvShape::Triangle, EnvShape::Plateau, EnvShape::Gauss, EnvShape::Expodec, EnvShape::Rexpodec][r.usize(0..6)];
        const P: [Palette; 6] = [Palette::Aurora, Palette::Cobalt, Palette::Coral, Palette::Wismut, Palette::Ember, Palette::Phosphor];
        loop {
            let p = P[r.usize(0..6)];
            if p != avoid { self.palette = p; break; }
        }
    }

    /// Random but playable values. The loop length, the quantize scale (v0.12.7) and MIX (v0.13.1)
    /// are never changed by the randomiser.
    pub fn randomize(&mut self, r: &mut fastrand::Rng) {
        self.density = r.u16(1..=8);
        self.size = r.u16(15..=200) * 10;
        self.position = r.u16(0..=40) * 50;
        self.spray = r.u16(0..=4) * 500;
        const P: [i8; 8] = [-12, -7, -5, 0, 0, 5, 7, 12];
        self.pitch = P[r.usize(0..P.len())];
        self.spread = r.u8(0..=12);
        // quantize is not randomised (v0.12.7): the scale stays what was set by hand
        self.reverse = [0u8, 0, 25, 50][r.usize(0..4)];
        self.feedback = r.u8(0..=10) * 5;
        self.blur = [0u8, 0, 10, 20, 35][r.usize(0..5)];
        self.env = [EnvShape::Hann, EnvShape::Triangle, EnvShape::Plateau, EnvShape::Gauss, EnvShape::Expodec, EnvShape::Rexpodec][r.usize(0..6)];
        // no more grains per second than the voices can play (spray stretches the grain length)
        let len_ms = (self.size as f32 * micromath::F32Ext::powf(2.0f32, SPRAY_SIZE_OCT_PER_S * (self.spray as f32 * 0.001 - SPRAY_SIZE_REF_S)))
            .max(150.0).min(2000.0);
        self.density = self.density.min(grain::max_density(len_ms as u32, N_VOICES));
    }
    pub fn capture(o: &Opts) -> Self {
        Self {
            density: o.swarm.density.value, size: o.swarm.size.value,
            position: o.swarm.position.value, spray: o.swarm.spray.value,
            loop_len: o.swarm.loop_len.value, pitch: o.pitch.pitch.value, spread: o.pitch.spread.value,
            quantize: o.pitch.quantize.value, reverse: o.pitch.reverse.value,
            feedback: o.mix.feedback.value, blur: o.mix.blur.value,
            palette: o.view.palette.value, env: o.swarm.envelope.value,
        }
    }

    pub fn apply(&self, o: &mut Opts) {
        o.swarm.density.value = self.density; o.swarm.size.value = self.size;
        o.swarm.position.value = self.position; o.swarm.spray.value = self.spray;
        o.swarm.loop_len.value = self.loop_len; o.pitch.pitch.value = self.pitch;
        o.pitch.spread.value = self.spread; o.pitch.quantize.value = self.quantize;
        o.pitch.reverse.value = self.reverse;
        o.mix.feedback.value = self.feedback; o.mix.blur.value = self.blur;
        o.view.palette.value = self.palette;
        o.swarm.envelope.value = self.env;
    }
}
