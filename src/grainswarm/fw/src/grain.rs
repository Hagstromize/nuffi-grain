//! Where a grain may play and which voice takes it. Pure functions, host-tested:
//! `rustc --test --edition 2021 fw/src/grain.rs`

/// Shortest grain worth starting (samples).
pub const MIN_LEN: f32 = 64.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// start delay behind the write head (samples)
    pub d0: f32,
    /// grain length (samples)
    pub len: f32,
}

/// Fit a grain of `len` samples at playback `speed` into the readable range `lo..=hi` (delay
/// behind the write head), as close to `want_d0` as possible.
pub fn place(len: f32, speed: f32, frozen: bool, want_d0: f32, lo: f32, hi: f32) -> Option<Placement> {
    let drift = if frozen { 0.0 } else { 1.0 } - speed;
    // a grain that would travel further than the whole range gets shorter
    let rate = drift.abs();
    let len = if rate * len > hi - lo { (hi - lo) / rate } else { len };
    if len < MIN_LEN {
        return None;
    }
    // start so that both ends of its path lie inside the range
    let travel = drift * len;
    let d0 = want_d0.max(lo - travel.min(0.0)).min(hi - travel.max(0.0));
    Some(Placement { d0, len })
}

/// A free voice, or `None` when all `n` are busy (bit set in `busy`): a running grain is never
/// cut off.
pub fn pick_voice(busy: u16, n: usize) -> Option<usize> {
    (0..n).find(|v| busy & (1 << v) == 0)
}

/// Most grains per second that `voices` voices can play at `len_ms` per grain (at least 1).
pub fn max_density(len_ms: u32, voices: u32) -> u16 {
    (voices * 1000 / len_ms.max(1)).clamp(1, u16::MAX as u32) as u16
}

/// Remembers one expensive result (soft-float `powf`) and recomputes it only when the input
/// has moved by more than [`Memo::STEP`], so CV noise does not defeat it.
pub struct Memo {
    x: f32,
    y: f32,
}

impl Memo {
    pub const STEP: f32 = 0.004;

    pub const fn new() -> Self {
        Self { x: f32::NAN, y: 0.0 }
    }

    pub fn get(&mut self, x: f32, f: impl FnOnce(f32) -> f32) -> f32 {
        // (also true for the initial NaN)
        let end = (x == 0.0 || x == 1.0) && x != self.x;
        if end || !((x - self.x).abs() <= Self::STEP) {
            self.x = x;
            self.y = f(x);
        }
        self.y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = 48000.0;
    const LO: f32 = 64.0;

    fn cases() -> impl Iterator<Item = (f32, f32, bool, f32, f32)> {
        let speeds = [-4.0f32, -2.0, -1.0, -0.25, 0.25, 0.5, 1.0, 1.5, 2.0, 4.0];
        let lens = [0.15f32, 0.5, 1.0, 2.0];
        let windows = [0.5f32, 1.0, 2.5, 5.4];
        speeds.into_iter().flat_map(move |s| lens.into_iter().flat_map(move |l| windows.into_iter().flat_map(move |w| {
            [false, true].into_iter().flat_map(move |f| [0.0f32, 0.3, 0.9, 1.0].into_iter().map(move |at| {
                let hi = (w * FS).min(262144.0 - LO);
                (l * FS, s, f, LO + at * (hi - LO), hi)
            }))
        })))
    }

    /// The whole grain stays inside the readable range: it is never cut off half way.
    #[test]
    fn grain_stays_inside_the_range_for_its_whole_life() {
        for (len, speed, frozen, want, hi) in cases() {
            let p = place(len, speed, frozen, want, LO, hi).expect("fits when shortened");
            let drift = if frozen { 0.0 } else { 1.0 } - speed;
            let end = p.d0 + drift * p.len;
            assert!(p.len <= len);
            for d in [p.d0, end] {
                assert!(d >= LO - 1.0 && d <= hi + 1.0, "len {len} speed {speed} frozen {frozen} hi {hi}: {p:?} ends at {end}");
            }
        }
    }

    /// A grain that fits keeps its length; a shortened one uses the whole range.
    #[test]
    fn only_shortens_as_much_as_needed() {
        for (len, speed, frozen, want, hi) in cases() {
            let drift = (if frozen { 0.0 } else { 1.0 } - speed).abs();
            let p = place(len, speed, frozen, want, LO, hi).unwrap();
            if drift * len <= hi - LO {
                assert_eq!(p.len, len);
            } else {
                assert!(drift * p.len >= (hi - LO) * 0.999, "{p:?}");
            }
        }
    }

    #[test]
    fn plain_grain_is_untouched() {
        assert_eq!(place(9600.0, 1.0, false, 20000.0, LO, 259200.0), Some(Placement { d0: 20000.0, len: 9600.0 }));
    }

    #[test]
    fn too_small_a_range_gives_no_grain() {
        assert_eq!(place(9600.0, 4.0, false, 100.0, LO, LO + 100.0), None);
    }

    #[test]
    fn busy_voices_are_never_stolen() {
        assert_eq!(pick_voice(0b0000_0101, 8), Some(1));
        assert_eq!(pick_voice(0xFF, 8), None);
    }

    #[test]
    fn density_limit_matches_the_voices() {
        assert_eq!(max_density(2000, 8), 4);
        assert_eq!(max_density(1000, 8), 8);
        assert_eq!(max_density(180, 8), 44);
        assert_eq!(max_density(60_000, 8), 1);
    }

    #[test]
    fn memo_ignores_noise_and_follows_real_changes() {
        let mut m = Memo::new();
        let mut calls = 0;
        let mut get = |x: f32| m.get(x, |x| { calls += 1; x * 2.0 });
        assert_eq!(get(1.0), 2.0);
        for noise in [0.0f32, 0.001, -0.002, 0.003] {
            assert_eq!(get(1.0 + noise), 2.0);
        }
        assert_eq!(get(1.5), 3.0);
        assert_eq!(get(0.0), 0.0);
        // the ends of a range are always exact (mix fully dry / wet)
        assert_eq!(get(0.003), 0.0);
        assert_eq!(get(0.5), 1.0);
        assert_eq!(get(0.997), 1.994);
        assert_eq!(get(1.0), 2.0);
        assert_eq!(calls, 6);
    }
}
