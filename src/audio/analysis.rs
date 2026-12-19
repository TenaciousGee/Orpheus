// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Real-time analysis of the samples actually sent to the DAC.
//!
//! The UI thread feeds stereo samples from the engine's visualisation tap and
//! calls [`Analyser::tick`] once per frame. Spectrum bands and meters are
//! exposed as numbers (drawn by Slint); the spectrogram and oscilloscope are
//! rendered into RGBA buffers.

use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::sync::Arc;

pub const FFT_SIZE: usize = 4096;
const HISTORY: usize = FFT_SIZE;

/// The level shown for silence: below anything a 24-bit DAC can produce.
pub const SILENCE_DB: f32 = -120.0;
/// Amplitudes below this are treated as silence by [`to_db`].
const SILENCE_AMPLITUDE: f32 = 1e-6;
/// A sample this close to full scale counts as clipping.
const CLIP_AMPLITUDE: f32 = 0.999;
/// Rate assumed until the engine reports the real one.
const DEFAULT_RATE_HZ: u32 = crate::audio::CD_RATE_HZ;

// Default meter ballistics (the user can change the first three).
const DEFAULT_FLOOR_DB: f32 = -90.0;
const DEFAULT_FALLOFF_DB_PER_SEC: f32 = 60.0;
const DEFAULT_PEAK_HOLD_SECS: f32 = 1.2;
/// VU meters integrate over 300 ms, as the IEC 60268-17 standard sets out.
const VU_INTEGRATION_SECS: f32 = 0.3;
const VU_MIN_WINDOW_SAMPLES: usize = 256;
/// Peak meter release, and how fast the held peak falls once its hold ends.
const PEAK_RELEASE_DB_PER_SEC: f32 = 20.0;
const PEAK_HOLD_RELEASE_DB_PER_SEC: f32 = 30.0;
/// Spectrum band peak markers start falling halfway through the hold time.
const BAND_PEAK_RELEASE_DB_PER_SEC: f32 = 40.0;
const BAND_PEAK_HOLD_FRACTION: f32 = 0.5;

/// Frequency span of the spectrum bars and of the spectrogram (capped at
/// the Nyquist frequency for low sample rates).
const SPECTRUM_LOW_HZ: f32 = 25.0;
const SPECTRUM_HIGH_HZ: f32 = 20_000.0;
const SPECTROGRAM_LOW_HZ: f32 = 30.0;
const SPECTROGRAM_HIGH_HZ: f32 = 22_000.0;
/// Spectrogram buffer size (pixels); Slint scales it to fit.
const SPECTROGRAM_WIDTH_PX: usize = 480;
const SPECTROGRAM_HEIGHT_PX: usize = 160;
/// Levels from `SPECTROGRAM_FLOOR_DB` up through `SPECTROGRAM_RANGE_DB` map
/// onto the palette, with a gamma that keeps quiet detail dark.
const SPECTROGRAM_FLOOR_DB: f32 = -110.0;
const SPECTROGRAM_RANGE_DB: f32 = 100.0;
const SPECTROGRAM_GAMMA: f32 = 1.3;

/// Oscilloscope: about 40 ms on screen (rate / 25), and how far back to look
/// for a rising zero crossing to trigger on, which keeps the trace still.
const SCOPE_WINDOWS_PER_SEC: usize = 25;
const SCOPE_MIN_SPAN_SAMPLES: usize = 512;
const SCOPE_TRIGGER_SEARCH_SAMPLES: usize = 512;

// Radial view automatic gain: the loudest band reaches `RADIAL_RIM_FILL` of
// the radius. The reference rises at once, falls by `RADIAL_GAIN_RELEASE`
// per frame (several seconds), and never drops below `RADIAL_GAIN_FLOOR`,
// so silence and hiss aren't blown up to fill the circle.
const RADIAL_RIM_FILL: f32 = 0.94;
const RADIAL_GAIN_RELEASE: f32 = 0.996;
const RADIAL_GAIN_FLOOR: f32 = 0.4;
const RADIAL_GAIN_START: f32 = 0.6;
/// How many of the lowest bands drive the hub's swell.
const RADIAL_BASS_BANDS: usize = 4;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Palette {
    Gold,
    Ice,
    Fire,
    Mono,
    /// A ramp taken from the current theme's dial glass and lighting.
    Custom([(f32, [f32; 3]); 4]),
}

impl Palette {
    /// The palette for a settings name; unknown names get the default (gold).
    pub fn from_name(s: &str) -> Palette {
        match s {
            "ice" => Palette::Ice,
            "fire" => Palette::Fire,
            "mono" => Palette::Mono,
            _ => Palette::Gold,
        }
    }

    /// Map 0..1 intensity to RGBA.
    pub fn map(self, t: f32) -> [u8; 4] {
        let t = t.clamp(0.0, 1.0);
        let custom;
        let stops: &[(f32, [f32; 3])] = match self {
            Palette::Custom(s) => {
                custom = s;
                &custom
            }
            Palette::Gold => &[(0.0, [0.02, 0.02, 0.02]), (0.35, [0.25, 0.16, 0.05]), (0.7, [0.83, 0.64, 0.30]), (1.0, [1.0, 0.96, 0.82])],
            Palette::Ice => &[(0.0, [0.01, 0.02, 0.05]), (0.4, [0.05, 0.25, 0.45]), (0.75, [0.35, 0.75, 0.95]), (1.0, [0.95, 1.0, 1.0])],
            Palette::Fire => &[(0.0, [0.02, 0.0, 0.02]), (0.35, [0.45, 0.02, 0.15]), (0.7, [0.95, 0.45, 0.05]), (1.0, [1.0, 0.95, 0.6])],
            Palette::Mono => &[(0.0, [0.02, 0.02, 0.02]), (1.0, [0.95, 0.95, 0.95])],
        };
        let mut c = stops[0].1;
        for w in stops.windows(2) {
            if t >= w[0].0 && t <= w[1].0 {
                let k = (t - w[0].0) / (w[1].0 - w[0].0);
                for (i, ch) in c.iter_mut().enumerate() {
                    *ch = w[0].1[i] + (w[1].1[i] - w[0].1[i]) * k;
                }
            }
        }
        [(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8, 255]
    }
}

pub struct Analyser {
    pub rate: u32,
    left: Vec<f32>,
    right: Vec<f32>,
    write: usize,
    fresh: usize,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    scratch: Vec<Complex<f32>>,
    mags_db: Vec<f32>,

    pub bands: Vec<f32>,
    pub band_peaks: Vec<f32>,
    band_peak_age: Vec<f32>,
    pub min_db: f32,
    pub falloff_db_s: f32,
    pub peak_hold_s: f32,

    /// Sample peak, dBFS, with fast attack and 20 dB/s release.
    pub peak_db: [f32; 2],
    pub peak_hold_db: [f32; 2],
    peak_hold_age: [f32; 2],
    /// VU (RMS, ~300 ms integration) in dBFS.
    pub vu_db: [f32; 2],
    pub clipped: [bool; 2],

    pub spec_w: usize,
    pub spec_h: usize,
    spectrogram: Vec<u8>,
    spec_col: usize,
    pub palette: Palette,
    /// Slow automatic gain for the radial view, so it fills the circle on
    /// quiet and loud material alike.
    radial_ref: f32,
}

impl Analyser {
    /// An analyser with `bands` spectrum bars, silent until fed.
    pub fn new(bands: usize) -> Analyser {
        let fft = FftPlanner::new().plan_fft_forward(FFT_SIZE);
        let window = (0..FFT_SIZE).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (FFT_SIZE - 1) as f32).cos()).collect();
        let (w, h) = (SPECTROGRAM_WIDTH_PX, SPECTROGRAM_HEIGHT_PX);
        Analyser {
            rate: DEFAULT_RATE_HZ,
            left: vec![0.0; HISTORY],
            right: vec![0.0; HISTORY],
            write: 0,
            fresh: 0,
            fft,
            window,
            scratch: vec![Complex::default(); FFT_SIZE],
            mags_db: vec![SILENCE_DB; FFT_SIZE / 2],
            bands: vec![SILENCE_DB; bands],
            band_peaks: vec![SILENCE_DB; bands],
            band_peak_age: vec![0.0; bands],
            min_db: DEFAULT_FLOOR_DB,
            falloff_db_s: DEFAULT_FALLOFF_DB_PER_SEC,
            peak_hold_s: DEFAULT_PEAK_HOLD_SECS,
            peak_db: [SILENCE_DB; 2],
            peak_hold_db: [SILENCE_DB; 2],
            peak_hold_age: [0.0; 2],
            vu_db: [SILENCE_DB; 2],
            clipped: [false; 2],
            spec_w: w,
            spec_h: h,
            spectrogram: vec![0; w * h * 4],
            spec_col: 0,
            palette: Palette::Gold,
            radial_ref: RADIAL_GAIN_START,
        }
    }

    /// Change the number of spectrum bars (their levels restart from silence).
    pub fn set_bands(&mut self, n: usize) {
        if n != self.bands.len() && n > 0 {
            self.bands = vec![SILENCE_DB; n];
            self.band_peaks = vec![SILENCE_DB; n];
            self.band_peak_age = vec![0.0; n];
        }
    }

    /// Feed interleaved stereo samples.
    #[allow(clippy::needless_range_loop, reason = "the index walks several per-channel arrays in step")]
    pub fn feed(&mut self, interleaved: &[f32]) {
        let mut frame_peak = [0.0f32; 2];
        for fr in interleaved.chunks_exact(2) {
            self.left[self.write] = fr[0];
            self.right[self.write] = fr[1];
            self.write = (self.write + 1) % HISTORY;
            frame_peak[0] = frame_peak[0].max(fr[0].abs());
            frame_peak[1] = frame_peak[1].max(fr[1].abs());
        }
        self.fresh += interleaved.len() / 2;
        for c in 0..2 {
            let db = to_db(frame_peak[c]);
            if db > self.peak_db[c] {
                self.peak_db[c] = db;
            }
            if frame_peak[c] >= CLIP_AMPLITUDE {
                self.clipped[c] = true;
            }
        }
    }

    /// Advance ballistics by `dt` seconds and recompute the spectrum.
    pub fn tick(&mut self, dt: f32, paused: bool) {
        let n_new = self.fresh.min(HISTORY);
        self.fresh = 0;

        // VU: RMS over the last ~300 ms with exponential smoothing.
        let win = ((self.rate as f32 * VU_INTEGRATION_SECS) as usize).clamp(VU_MIN_WINDOW_SAMPLES, HISTORY);
        for c in 0..2 {
            let buf = if c == 0 { &self.left } else { &self.right };
            let mut acc = 0.0f64;
            for i in 0..win {
                let s = buf[(self.write + HISTORY - 1 - i) % HISTORY] as f64;
                acc += s * s;
            }
            // RMS of a sine is peak / sqrt(2); scale so a full-scale sine reads 0 dB.
            let rms_db = if n_new == 0 && paused { SILENCE_DB } else { to_db((acc / win as f64).sqrt() as f32 * std::f32::consts::SQRT_2) };
            let k = (dt / VU_INTEGRATION_SECS).min(1.0);
            self.vu_db[c] += (rms_db - self.vu_db[c]) * k;

            self.peak_db[c] = (self.peak_db[c] - PEAK_RELEASE_DB_PER_SEC * dt).max(SILENCE_DB);
            if self.peak_db[c] >= self.peak_hold_db[c] {
                self.peak_hold_db[c] = self.peak_db[c];
                self.peak_hold_age[c] = 0.0;
            } else {
                self.peak_hold_age[c] += dt;
                if self.peak_hold_age[c] > self.peak_hold_s {
                    self.peak_hold_db[c] = (self.peak_hold_db[c] - PEAK_HOLD_RELEASE_DB_PER_SEC * dt).max(self.peak_db[c]);
                }
            }
        }

        if n_new == 0 {
            for b in self.bands.iter_mut() {
                *b = (*b - self.falloff_db_s * dt).max(self.min_db);
            }
            self.decay_band_peaks(dt);
            return;
        }

        // Spectrum of the most recent FFT_SIZE samples (mono mix).
        for i in 0..FFT_SIZE {
            let idx = (self.write + HISTORY - FFT_SIZE + i) % HISTORY;
            let m = 0.5 * (self.left[idx] + self.right[idx]);
            self.scratch[i] = Complex::new(m * self.window[i], 0.0);
        }
        self.fft.process(&mut self.scratch);
        // Hann window coherent gain is 0.5; normalise so a full-scale sine reads 0 dB.
        let norm = 2.0 / (FFT_SIZE as f32 * 0.5);
        for (i, m) in self.mags_db.iter_mut().enumerate() {
            *m = to_db(self.scratch[i].norm() * norm);
        }

        let n = self.bands.len();
        let nyq = self.rate as f32 / 2.0;
        let (f_lo, f_hi) = (SPECTRUM_LOW_HZ, nyq.min(SPECTRUM_HIGH_HZ));
        let bin_hz = self.rate as f32 / FFT_SIZE as f32;
        for b in 0..n {
            let lo = f_lo * (f_hi / f_lo).powf(b as f32 / n as f32);
            let hi = f_lo * (f_hi / f_lo).powf((b + 1) as f32 / n as f32);
            let i0 = ((lo / bin_hz) as usize).clamp(1, self.mags_db.len() - 1);
            let i1 = ((hi / bin_hz).ceil() as usize).clamp(i0 + 1, self.mags_db.len());
            let v = self.mags_db[i0..i1].iter().copied().fold(SILENCE_DB, f32::max);
            let cur = &mut self.bands[b];
            *cur = if v > *cur { v } else { (*cur - self.falloff_db_s * dt).max(v).max(self.min_db) };
            if *cur >= self.band_peaks[b] {
                self.band_peaks[b] = *cur;
                self.band_peak_age[b] = 0.0;
            }
        }
        self.decay_band_peaks(dt);
        self.push_spectrogram_column();
    }

    fn decay_band_peaks(&mut self, dt: f32) {
        for (p, age) in self.band_peaks.iter_mut().zip(self.band_peak_age.iter_mut()) {
            *age += dt;
            if *age > self.peak_hold_s * BAND_PEAK_HOLD_FRACTION {
                *p = (*p - BAND_PEAK_RELEASE_DB_PER_SEC * dt).max(self.min_db);
            }
        }
    }

    /// Normalised 0..1 band level for drawing.
    pub fn band_level(&self, i: usize) -> f32 {
        ((self.bands[i] - self.min_db) / -self.min_db).clamp(0.0, 1.0)
    }

    /// A band's held peak, scaled 0..1 between the floor and 0 dB.
    pub fn band_peak_level(&self, i: usize) -> f32 {
        ((self.band_peaks[i] - self.min_db) / -self.min_db).clamp(0.0, 1.0)
    }

    /// Change palette, clearing the spectrogram so old colours don't linger.
    pub fn set_palette(&mut self, p: Palette) {
        if p != self.palette {
            self.palette = p;
            self.spectrogram.fill(0);
        }
    }

    fn push_spectrogram_column(&mut self) {
        let (w, h) = (self.spec_w, self.spec_h);
        let x = self.spec_col;
        let nyq = self.rate as f32 / 2.0;
        let bin_hz = self.rate as f32 / FFT_SIZE as f32;
        let (f_lo, f_hi) = (SPECTROGRAM_LOW_HZ, nyq.min(SPECTROGRAM_HIGH_HZ));
        for y in 0..h {
            let t = 1.0 - y as f32 / (h - 1) as f32;
            let f = f_lo * (f_hi / f_lo).powf(t);
            let bin = ((f / bin_hz) as usize).clamp(1, self.mags_db.len() - 1);
            let v = ((self.mags_db[bin] - SPECTROGRAM_FLOOR_DB) / SPECTROGRAM_RANGE_DB).clamp(0.0, 1.0);
            let px = self.palette.map(v.powf(SPECTROGRAM_GAMMA));
            let o = (y * w + x) * 4;
            self.spectrogram[o..o + 4].copy_from_slice(&px);
        }
        self.spec_col = (self.spec_col + 1) % w;
    }

    /// Spectrogram as a scrolling RGBA image (newest column on the right).
    pub fn render_spectrogram(&self) -> (usize, usize, Vec<u8>) {
        let (w, h) = (self.spec_w, self.spec_h);
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            let row = y * w * 4;
            let split = self.spec_col * 4;
            let tail = &self.spectrogram[row + split..row + w * 4];
            let head = &self.spectrogram[row..row + split];
            out[row..row + tail.len()].copy_from_slice(tail);
            out[row + tail.len()..row + w * 4].copy_from_slice(head);
        }
        (w, h, out)
    }

    /// The radial spectrum: one spoke per band, mirrored left and right with
    /// the bass at the top. Each spoke is a wedge, so it starts as a point
    /// near the centre and widens outwards (a sense of perspective), reaching
    /// out as far as its band is loud. A peak marker sits at each band's
    /// recent maximum and drifts back towards the centre, and the hub swells
    /// with the bass.
    pub fn render_radial(&mut self, size: usize, peak_rgb: [u8; 3]) -> Vec<u8> {
        let s = size.max(16);
        let mut img = vec![0u8; s * s * 4];
        let n = self.bands.len();
        if n == 0 {
            return img;
        }
        // Display curve: lift the treble (music naturally falls away there,
        // which would leave the lower half bare) and open up the mid range so
        // spokes use the whole radius.
        let shape = |i: usize, v: f32| {
            let tilt = 0.25 * i as f32 / (n - 1).max(1) as f32;
            (v + tilt * v.sqrt()).clamp(0.0, 1.0).powf(0.8)
        };
        let mut levels: Vec<f32> = (0..n).map(|i| shape(i, self.band_level(i))).collect();
        let mut peaks: Vec<f32> = (0..n).map(|i| shape(i, self.band_peak_level(i))).collect();
        // Automatic gain (see the RADIAL_* constants).
        let loudest = levels.iter().cloned().fold(0.0f32, f32::max);
        self.radial_ref = loudest.max(self.radial_ref * RADIAL_GAIN_RELEASE).max(RADIAL_GAIN_FLOOR);
        let gain = RADIAL_RIM_FILL / self.radial_ref;
        for v in levels.iter_mut().chain(peaks.iter_mut()) {
            *v = (*v * gain).min(1.0);
        }
        let c = (s as f32 - 1.0) / 2.0;
        let rmax = s as f32 / 2.0 - 1.5;
        let bass_bands = RADIAL_BASS_BANDS.min(n);
        let bass = levels.iter().take(bass_bands).sum::<f32>() / bass_bands as f32;
        let r0 = rmax * (0.07 + 0.06 * bass);
        let span = rmax - r0;
        let half_width = 0.4f32; // of each band's slot
        let slot_angle = std::f32::consts::PI / n as f32;
        let rgb3 = |c: [u8; 4]| [c[0], c[1], c[2]];
        let hub = rgb3(self.palette.map(0.35));
        for y in 0..s {
            for x in 0..s {
                let (dx, dy) = (x as f32 - c, y as f32 - c);
                let r = (dx * dx + dy * dy).sqrt();
                if r > rmax + 3.0 {
                    continue;
                }
                let o = (y * s + x) * 4;
                let mut put = |rgb: [u8; 3], a: f32| {
                    let a = a.clamp(0.0, 1.0);
                    if a <= 0.0 {
                        return;
                    }
                    // "Over" blending onto what is already there.
                    let da = img[o + 3] as f32 / 255.0;
                    let out_a = a + da * (1.0 - a);
                    for k in 0..3 {
                        let src = rgb[k] as f32 * a;
                        let dst = img[o + k] as f32 * da * (1.0 - a);
                        img[o + k] = ((src + dst) / out_a.max(1e-6)).round().min(255.0) as u8;
                    }
                    img[o + 3] = (out_a * 255.0).round() as u8;
                };
                // Faint hub ring.
                let ring = 1.0 - (r - r0).abs();
                if ring > 0.0 {
                    put(hub, ring * 0.35);
                }
                if r < r0 - 0.5 {
                    continue;
                }
                // Mirrored angle: 0 at the top, 1 at the bottom, either side.
                let a = dx.atan2(-dy).abs() / std::f32::consts::PI;
                let u = (a * n as f32).min(n as f32 - 0.0001);
                let b = u as usize;
                let d = (u - b as f32 - 0.5).abs();
                // Antialiased spoke edges, measured along the arc at this radius.
                let slot_px = (r * slot_angle).max(0.5);
                let ang = ((half_width - d) * slot_px + 0.5).clamp(0.0, 1.0);
                if ang <= 0.0 {
                    continue;
                }
                let t = ((r - r0) / span).clamp(0.0, 1.0);
                let reach = r0 + span * levels[b];
                let body = (reach - r + 0.5).clamp(0.0, 1.0) * (r - r0 + 0.5).clamp(0.0, 1.0);
                if body > 0.0 {
                    let col = rgb3(self.palette.map(0.25 + 0.75 * t));
                    put(col, ang * body * (0.45 + 0.55 * t));
                }
                // Peak marker: thicker the further out it is.
                if peaks[b] > 0.01 {
                    let p = r0 + span * peaks[b];
                    let th = 1.0 + 2.6 * (p / rmax);
                    let pk = (th / 2.0 - (r - p).abs() + 0.5).clamp(0.0, 1.0);
                    if pk > 0.0 {
                        put(peak_rgb, ang * pk);
                    }
                }
            }
        }
        img
    }

    /// Oscilloscope: left and right channels overlaid, the right dimmer.
    pub fn render_scope(&self, w: usize, h: usize) -> Vec<u8> {
        let mut img = vec![0u8; w * h * 4];
        // Trace colours come from the palette, so the scope matches the spectrogram.
        let shade = |t: f32, a: u8| {
            let c = self.palette.map(t);
            [c[0], c[1], c[2], a]
        };
        // Centre line
        let centre = shade(0.4, 110);
        for x in 0..w {
            put(&mut img, w, x, h / 2, centre);
        }
        // Leave room in the history for the trigger search.
        let span = (self.rate as usize / SCOPE_WINDOWS_PER_SEC).clamp(SCOPE_MIN_SPAN_SAMPLES, HISTORY - 2 * SCOPE_TRIGGER_SEARCH_SAMPLES);
        // Trigger on a rising zero crossing for a stable picture.
        let start_base = (self.write + 2 * HISTORY - span - SCOPE_TRIGGER_SEARCH_SAMPLES) % HISTORY;
        let mut trig = 0;
        for i in 0..SCOPE_TRIGGER_SEARCH_SAMPLES {
            let a = self.left[(start_base + i) % HISTORY];
            let b = self.left[(start_base + i + 1) % HISTORY];
            if a <= 0.0 && b > 0.0 {
                trig = i;
                break;
            }
        }
        let start = (start_base + trig) % HISTORY;
        for (ch, col) in [(1usize, shade(0.62, 200)), (0usize, shade(0.88, 255))] {
            let buf = if ch == 0 { &self.left } else { &self.right };
            let mut prev_y: Option<usize> = None;
            for x in 0..w {
                let s = buf[(start + x * span / w) % HISTORY];
                let y = (((1.0 - s.clamp(-1.0, 1.0)) * 0.5) * (h - 1) as f32) as usize;
                let (a, b) = match prev_y {
                    Some(p) => (p.min(y), p.max(y)),
                    None => (y, y),
                };
                for yy in a..=b {
                    put(&mut img, w, x, yy, col);
                }
                prev_y = Some(y);
            }
        }
        img
    }
}

fn put(img: &mut [u8], w: usize, x: usize, y: usize, c: [u8; 4]) {
    let o = (y * w + x) * 4;
    if o + 4 <= img.len() {
        img[o..o + 4].copy_from_slice(&c);
    }
}

/// Amplitude (1.0 = full scale) to dBFS, with silence pinned to [`SILENCE_DB`].
pub fn to_db(x: f32) -> f32 {
    if x <= SILENCE_AMPLITUDE {
        SILENCE_DB
    } else {
        crate::audio::gain_to_db(f64::from(x)) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radial_spokes_reach_with_level_and_mirror() {
        let mut a = Analyser::new(32);
        a.min_db = -60.0;
        // Loud low band, quiet high band.
        for (i, b) in a.bands.iter_mut().enumerate() {
            *b = if i < 4 { -3.0 } else { -57.0 };
        }
        a.band_peaks = a.bands.clone();
        let s = 200;
        let img = a.render_radial(s, [255, 0, 0]);
        assert_eq!(img.len(), s * s * 4);
        let alpha = |x: usize, y: usize| img[(y * s + x) * 4 + 3];
        // Straight up (the bass) is lit far out; straight down (treble) is not.
        assert!(alpha(s / 2 + 4, 12) > 0, "bass spoke should reach near the edge");
        assert_eq!(alpha(s / 2 + 4, s - 12), 0);
        // Mirrored left and right.
        for (x, y) in [(60usize, 40usize), (70, 30), (40, 90)] {
            assert_eq!(alpha(x, y), alpha(s - 1 - x, y), "at {x},{y}");
        }
        // Spokes widen outwards: more lit pixels on an outer ring than an inner one (per unit length).
        let lit_on = |r: f32| {
            let mut lit = 0;
            for k in 0..720 {
                let t = k as f32 / 720.0 * std::f32::consts::TAU;
                let (x, y) = ((s as f32 / 2.0 + r * t.sin()) as usize, (s as f32 / 2.0 - r * t.cos()) as usize);
                if alpha(x, y) > 0 {
                    lit += 1;
                }
            }
            lit
        };
        assert!(lit_on(80.0) >= lit_on(30.0) / 2);
    }

    #[test]
    fn scope_renders_at_all_rates() {
        for rate in [8_000, 44_100, 96_000, 192_000, 384_000] {
            let mut a = Analyser::new(16);
            a.rate = rate;
            a.feed(&vec![0.5; 4096]);
            assert_eq!(a.render_scope(64, 32).len(), 64 * 32 * 4);
        }
    }

    #[test]
    fn sine_lands_in_right_band_at_0db() {
        let mut a = Analyser::new(32);
        a.rate = 48_000;
        let f = 1000.0;
        let s: Vec<f32> = (0..FFT_SIZE * 2)
            .flat_map(|i| {
                let v = (2.0 * std::f32::consts::PI * f * i as f32 / 48_000.0).sin();
                [v, v]
            })
            .collect();
        a.feed(&s);
        a.tick(0.033, false);
        let (best, _) = a.bands.iter().enumerate().fold((0, -200.0), |acc, (i, &v)| if v > acc.1 { (i, v) } else { acc });
        let lo = 25.0f32 * (20_000.0f32 / 25.0).powf(best as f32 / 32.0);
        let hi = 25.0f32 * (20_000.0f32 / 25.0).powf((best + 1) as f32 / 32.0);
        assert!(lo <= 1000.0 && 1000.0 <= hi, "band {best} {lo}-{hi}");
        assert!(a.bands[best] > -1.5 && a.bands[best] < 0.5, "level {}", a.bands[best]);
        // One frame of 20 dB/s release has been applied.
        assert!(a.peak_db[0] > -1.0 && a.peak_db[0] <= 0.0);
    }
}
