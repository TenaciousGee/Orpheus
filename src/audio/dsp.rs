// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Sound processing: graphic equaliser, headphone crossfeed, balance and
//! stereo width, and LADSPA plugins (the standard Linux audio plugin format,
//! as used by the swh, CMT, Calf and TAP collections).
//!
//! All processing is done in 64-bit floating point on the decoded samples,
//! before volume and dither. It is bypassed entirely in bit-perfect mode, and
//! when nothing is switched on the samples pass through untouched.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Settings closer to neutral than these count as off, so a slider left a
/// hair from zero doesn't keep the processing (and its dither) running.
const NEUTRAL_EQ_DB: f32 = 0.01;
const NEUTRAL_BALANCE: f32 = 0.001;
const NEUTRAL_WIDTH: f32 = 0.001;
/// Equaliser band shape: Q of about 1.41 is one octave wide, so the ten
/// octave-spaced bands meet without gaps or big overlaps.
const EQ_BAND_Q: f64 = std::f64::consts::SQRT_2;

/// Centre frequencies of the graphic equaliser (Hz).
pub const EQ_BANDS: [f64; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

/// Graphic EQ presets (dB per band).
pub const EQ_PRESETS: &[(&str, [f32; 10])] = &[
    ("Flat", [0.0; 10]),
    ("Bass boost", [6.0, 5.0, 4.0, 2.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Bass cut", [-6.0, -5.0, -3.0, -1.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Treble boost", [0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.5, 3.0, 4.5, 5.5]),
    ("Treble cut", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -2.5, -4.0, -5.0]),
    ("Loudness", [5.0, 4.0, 2.0, 0.0, -1.0, -1.0, 0.0, 1.5, 3.0, 4.0]),
    ("Vocal", [-2.0, -2.0, -1.0, 1.0, 3.0, 3.5, 3.0, 1.5, 0.0, -1.0]),
    ("Acoustic", [3.0, 3.0, 2.0, 0.5, 1.0, 1.0, 2.0, 2.5, 2.0, 1.5]),
    ("Classical", [3.0, 2.5, 2.0, 1.0, -1.0, -1.0, 0.0, 1.5, 2.5, 3.0]),
    ("Jazz", [3.0, 2.0, 1.0, 1.5, -1.0, -1.0, 0.0, 1.0, 2.0, 2.5]),
    ("Rock", [4.5, 3.5, 2.0, 0.5, -1.0, -0.5, 1.0, 2.5, 3.5, 4.0]),
    ("Electronic", [5.0, 4.5, 1.5, 0.0, -1.5, 1.0, 0.5, 1.0, 3.5, 4.5]),
    ("Late night (quiet)", [4.0, 3.0, 1.5, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.5]),
];

/// Crossfeed strengths, after the classic bs2b settings: (name, cut-off Hz, feed dB).
pub const CROSSFEED_LEVELS: &[(&str, f64, f64)] =
    &[("Default (700 Hz, 4.5 dB)", 700.0, 4.5), ("Chu Moy (700 Hz, 6 dB)", 700.0, 6.0), ("Jan Meier (650 Hz, 9.5 dB)", 650.0, 9.5)];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginSlot {
    pub enabled: bool,
    /// Plugin library file and the plugin's label within it.
    pub path: String,
    pub label: String,
    pub name: String,
    /// Control port values, in port order (input controls only).
    pub controls: Vec<f32>,
}

impl Default for PluginSlot {
    fn default() -> Self {
        PluginSlot { enabled: true, path: String::new(), label: String::new(), name: String::new(), controls: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DspSettings {
    /// Master switch for everything below.
    pub enabled: bool,
    pub eq_enabled: bool,
    pub eq_gains: [f32; 10],
    pub eq_preset: String,
    /// Extra gain before the EQ (dB). With `eq_auto_preamp` the level is
    /// lowered by the largest boost so the EQ can't clip.
    pub eq_preamp: f32,
    pub eq_auto_preamp: bool,
    pub crossfeed: bool,
    pub crossfeed_level: usize,
    /// -1 (left) .. 1 (right).
    pub balance: f32,
    /// 0 mono, 1 normal, up to 2 extra wide.
    pub width: f32,
    pub plugins: Vec<PluginSlot>,
}

impl Default for DspSettings {
    fn default() -> Self {
        DspSettings {
            enabled: false,
            eq_enabled: true,
            eq_gains: [0.0; 10],
            eq_preset: "Flat".into(),
            eq_preamp: 0.0,
            eq_auto_preamp: true,
            crossfeed: false,
            crossfeed_level: 0,
            balance: 0.0,
            width: 1.0,
            plugins: Vec::new(),
        }
    }
}

impl DspSettings {
    /// Whether any stage would change the sound.
    pub fn active(&self) -> bool {
        self.enabled
            && ((self.eq_enabled && (self.eq_gains.iter().any(|g| g.abs() > NEUTRAL_EQ_DB) || self.eq_preamp.abs() > NEUTRAL_EQ_DB))
                || self.crossfeed
                || self.balance.abs() > NEUTRAL_BALANCE
                || (self.width - 1.0).abs() > NEUTRAL_WIDTH
                || self.plugins.iter().any(|p| p.enabled))
    }

    /// The equaliser's level change: the user's preamp, plus (with auto
    /// preamp on) enough cut to undo the largest band boost, so it can't clip.
    pub fn preamp_db(&self) -> f64 {
        let auto = if self.eq_auto_preamp { -(self.eq_gains.iter().cloned().fold(0.0f32, f32::max)) } else { 0.0 };
        (self.eq_preamp + auto) as f64
    }
}

/// Settings shared between the UI and the audio thread.
#[derive(Default)]
pub struct DspShared {
    gen: AtomicU64,
    settings: Mutex<DspSettings>,
}

impl DspShared {
    /// Publish new settings; the audio thread picks them up at its next block.
    pub fn set(&self, s: DspSettings) {
        *self.settings.lock() = s;
        self.gen.fetch_add(1, Ordering::Release);
    }
    pub fn get(&self) -> DspSettings {
        self.settings.lock().clone()
    }
    /// Bumped on every change, so the audio thread can tell when to rebuild its filters.
    pub fn generation(&self) -> u64 {
        self.gen.load(Ordering::Acquire)
    }
}

// ---------------------------------------------------------------------------
// Building blocks

/// RBJ "Audio EQ Cookbook" peaking filter, transposed direct form II.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    /// A peaking EQ filter, from Robert Bristow-Johnson's "Audio EQ Cookbook"
    /// (https://www.w3.org/TR/audio-eq-cookbook/). The numbers in it are the
    /// cookbook's own, kept as written so the code can be checked against it.
    fn peaking(rate: f64, f0: f64, q: f64, gain_db: f64) -> Biquad {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * f0 / rate;
        let (sn, cs) = w0.sin_cos();
        let alpha = sn / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Biquad {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cs) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cs) / a0,
            a2: (1.0 - alpha / a) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    /// Gain (linear) at frequency `f`, for tests and the response curve.
    #[cfg(test)]
    fn response(&self, rate: f64, f: f64) -> f64 {
        use num_complex_lite::C;
        let w = 2.0 * std::f64::consts::PI * f / rate;
        let z1 = C::cis(-w);
        let z2 = C::cis(-2.0 * w);
        let num = C::re(self.b0) + z1.scale(self.b1) + z2.scale(self.b2);
        let den = C::re(1.0) + z1.scale(self.a1) + z2.scale(self.a2);
        num.abs() / den.abs()
    }
}

#[cfg(test)]
mod num_complex_lite {
    #[derive(Clone, Copy)]
    pub struct C(pub f64, pub f64);
    impl C {
        pub fn re(x: f64) -> C {
            C(x, 0.0)
        }
        pub fn cis(w: f64) -> C {
            C(w.cos(), w.sin())
        }
        pub fn scale(self, k: f64) -> C {
            C(self.0 * k, self.1 * k)
        }
        pub fn abs(self) -> f64 {
            (self.0 * self.0 + self.1 * self.1).sqrt()
        }
    }
    impl std::ops::Add for C {
        type Output = C;
        fn add(self, o: C) -> C {
            C(self.0 + o.0, self.1 + o.1)
        }
    }
}

/// Bauer stereophonic-to-binaural crossfeed (the bs2b design): a low-passed
/// copy of each channel is fed to the other, and the direct signal gets a
/// matching high shelf, so speakers-in-the-room imaging is approximated on
/// headphones without dulling the sound.
struct Crossfeed {
    a0_lo: f64,
    b1_lo: f64,
    a0_hi: f64,
    a1_hi: f64,
    b1_hi: f64,
    gain: f64,
    lo: [f64; 2],
    hi: [f64; 2],
    asis: [f64; 2],
}

impl Crossfeed {
    /// Coefficients as in libbs2b by Boris Mikhaylov (http://bs2b.sourceforge.net),
    /// whose formulas (and their numbers) are followed as written.
    fn new(rate: f64, fcut: f64, feed_db: f64) -> Crossfeed {
        let gb_lo = feed_db * -5.0 / 6.0 - 3.0;
        let gb_hi = feed_db / 6.0 - 3.0;
        let g_lo = super::db_to_gain(gb_lo);
        let g_hi = 1.0 - super::db_to_gain(gb_hi);
        let fc_hi = fcut * 2f64.powf((gb_lo - super::gain_to_db(g_hi)) / 12.0);
        let x = (-2.0 * std::f64::consts::PI * fcut / rate).exp();
        let (b1_lo, a0_lo) = (x, g_lo * (1.0 - x));
        let x = (-2.0 * std::f64::consts::PI * fc_hi / rate).exp();
        let (b1_hi, a0_hi, a1_hi) = (x, 1.0 - g_hi * (1.0 - x), -x);
        Crossfeed { a0_lo, b1_lo, a0_hi, a1_hi, b1_hi, gain: 1.0 / (1.0 - g_hi + g_lo), lo: [0.0; 2], hi: [0.0; 2], asis: [0.0; 2] }
    }

    #[inline]
    #[allow(clippy::needless_range_loop, reason = "the index walks several per-channel arrays in step")]
    fn run(&mut self, l: f64, r: f64) -> (f64, f64) {
        let input = [l, r];
        for c in 0..2 {
            self.lo[c] = self.a0_lo * input[c] + self.b1_lo * self.lo[c];
            self.hi[c] = self.a0_hi * input[c] + self.a1_hi * self.asis[c] + self.b1_hi * self.hi[c];
            self.asis[c] = input[c];
        }
        ((self.hi[0] + self.lo[1]) * self.gain, (self.hi[1] + self.lo[0]) * self.gain)
    }
}

// ---------------------------------------------------------------------------
// The processor

pub struct Dsp {
    shared: Arc<DspShared>,
    gen: u64,
    rate: f64,
    channels: usize,
    active: bool,
    preamp: f64,
    eq: Vec<Vec<Biquad>>, // [channel][band]
    crossfeed: Option<Crossfeed>,
    balance: (f64, f64),
    width: f64,
    plugins: Vec<super::ladspa::Instance>,
    scratch: Vec<Vec<f32>>,
}

impl Dsp {
    pub fn new(shared: Arc<DspShared>, rate: u32, channels: usize) -> Dsp {
        let mut d = Dsp {
            shared,
            gen: u64::MAX,
            rate: rate as f64,
            channels: channels.max(1),
            active: false,
            preamp: 1.0,
            eq: Vec::new(),
            crossfeed: None,
            balance: (1.0, 1.0),
            width: 1.0,
            plugins: Vec::new(),
            scratch: Vec::new(),
        };
        d.refresh();
        d
    }

    /// Pick up changed settings (cheap when nothing changed).
    fn refresh(&mut self) {
        let g = self.shared.generation();
        if g == self.gen {
            return;
        }
        self.gen = g;
        let s = self.shared.get();
        self.active = s.active();
        if !self.active {
            self.plugins.clear();
            return;
        }
        let nyquist = self.rate / 2.0;
        self.eq = if s.eq_enabled {
            (0..self.channels)
                .map(|_| {
                    EQ_BANDS
                        .iter()
                        .zip(s.eq_gains.iter())
                        .filter(|(f, g)| g.abs() > 0.01 && **f < nyquist * 0.9)
                        .map(|(f, g)| Biquad::peaking(self.rate, *f, EQ_BAND_Q, *g as f64))
                        .collect()
                })
                .collect()
        } else {
            Vec::new()
        };
        self.preamp = if s.eq_enabled { super::db_to_gain(s.preamp_db()) } else { 1.0 };
        self.crossfeed = (s.crossfeed && self.channels >= 2).then(|| {
            let (_, f, db) = CROSSFEED_LEVELS[s.crossfeed_level.min(CROSSFEED_LEVELS.len() - 1)];
            Crossfeed::new(self.rate, f, db)
        });
        // Constant-power-ish balance: only the far side is turned down.
        let b = s.balance.clamp(-1.0, 1.0) as f64;
        self.balance = (if b > 0.0 { 1.0 - b } else { 1.0 }, if b < 0.0 { 1.0 + b } else { 1.0 });
        self.width = s.width.clamp(0.0, 2.0) as f64;
        self.plugins = s
            .plugins
            .iter()
            .filter(|p| p.enabled)
            .filter_map(|p| match super::ladspa::Instance::new(p, self.rate as u32, self.channels) {
                Ok(i) => Some(i),
                Err(e) => {
                    log::warn!("plugin {}: {e:#}", p.name);
                    None
                }
            })
            .collect();
    }

    pub fn is_active(&mut self) -> bool {
        self.refresh();
        self.active
    }

    /// Process interleaved samples in place (`i32` full scale).
    #[allow(clippy::needless_range_loop, reason = "the index walks several per-channel arrays in step")]
    pub fn process(&mut self, v: &mut [i32]) {
        self.refresh();
        if !self.active {
            return;
        }
        let ch = self.channels;
        let frames = v.len() / ch;
        const K: f64 = 2_147_483_648.0;
        // Deinterleave to f32 planes for plugins, process the rest per frame in f64.
        let use_plugins = !self.plugins.is_empty();
        if use_plugins {
            self.scratch.resize_with(ch, Vec::new);
            for p in self.scratch.iter_mut() {
                p.clear();
                p.reserve(frames);
            }
        }
        for f in 0..frames {
            let mut s = [0.0f64; 8];
            for c in 0..ch.min(8) {
                let mut x = v[f * ch + c] as f64 / K * self.preamp;
                if let Some(bands) = self.eq.get_mut(c) {
                    for b in bands.iter_mut() {
                        x = b.run(x);
                    }
                }
                s[c] = x;
            }
            if ch >= 2 {
                if let Some(x) = self.crossfeed.as_mut() {
                    let (l, r) = x.run(s[0], s[1]);
                    s[0] = l;
                    s[1] = r;
                }
                if (self.width - 1.0).abs() > 1e-6 {
                    let mid = (s[0] + s[1]) * 0.5;
                    let side = (s[0] - s[1]) * 0.5 * self.width;
                    s[0] = mid + side;
                    s[1] = mid - side;
                }
                s[0] *= self.balance.0;
                s[1] *= self.balance.1;
            }
            if use_plugins {
                for c in 0..ch.min(8) {
                    self.scratch[c].push(s[c] as f32);
                }
            } else {
                for c in 0..ch.min(8) {
                    v[f * ch + c] = (s[c] * K).clamp(i32::MIN as f64, i32::MAX as f64) as i32;
                }
            }
        }
        if use_plugins {
            for p in self.plugins.iter_mut() {
                p.run(&mut self.scratch);
            }
            for f in 0..frames {
                for c in 0..ch.min(8) {
                    let x = self.scratch[c].get(f).copied().unwrap_or(0.0) as f64;
                    v[f * ch + c] = (x * K).clamp(i32::MIN as f64, i32::MAX as f64) as i32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaking_filter_hits_its_gain() {
        for g in [-6.0, 3.0, 9.0] {
            let b = Biquad::peaking(44100.0, 1000.0, std::f64::consts::SQRT_2, g);
            let db = 20.0 * b.response(44100.0, 1000.0).log10();
            assert!((db - g).abs() < 0.05, "{db} vs {g}");
            // Far away it leaves the sound alone.
            assert!((20.0 * b.response(44100.0, 20.0).log10()).abs() < 0.2);
        }
    }

    #[test]
    fn flat_settings_are_bit_transparent() {
        let shared = Arc::new(DspShared::default());
        shared.set(DspSettings { enabled: true, ..Default::default() });
        let mut d = Dsp::new(shared, 44100, 2);
        let orig: Vec<i32> = (0..2000).map(|i| ((i as f64 * 0.1).sin() * 1e9) as i32).collect();
        let mut v = orig.clone();
        d.process(&mut v);
        assert_eq!(v, orig);
    }

    #[test]
    fn crossfeed_mixes_and_keeps_mono_level() {
        let shared = Arc::new(DspShared::default());
        shared.set(DspSettings { enabled: true, crossfeed: true, ..Default::default() });
        let mut d = Dsp::new(shared.clone(), 44100, 2);
        // A low tone hard left leaks into the right channel.
        let mut v: Vec<i32> =
            (0..44100).flat_map(|i| [((i as f64 * 2.0 * std::f64::consts::PI * 100.0 / 44100.0).sin() * 1e9) as i32, 0]).collect();
        d.process(&mut v);
        let right: f64 = v[40000..].iter().skip(1).step_by(2).map(|&x| (x as f64).abs()).sum();
        assert!(right > 0.0);
        // A centred (mono) signal comes out at about the same level.
        let mut d = Dsp::new(shared, 44100, 2);
        let mut m: Vec<i32> = (0..44100)
            .flat_map(|i| {
                let x = ((i as f64 * 2.0 * std::f64::consts::PI * 100.0 / 44100.0).sin() * 1e9) as i32;
                [x, x]
            })
            .collect();
        let before: f64 = m[40000..].iter().map(|&x| (x as f64).abs()).sum();
        d.process(&mut m);
        let after: f64 = m[40000..].iter().map(|&x| (x as f64).abs()).sum();
        assert!((after / before - 1.0).abs() < 0.05, "{}", after / before);
    }

    #[test]
    fn auto_preamp_prevents_boost_clipping() {
        let s = DspSettings { enabled: true, eq_gains: [6.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0], ..Default::default() };
        assert_eq!(s.preamp_db(), -6.0);
        assert!(s.active());
        assert!(!DspSettings::default().active());
    }
}
