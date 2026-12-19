// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Everything that touches sound: decoding files to integer PCM, the output
//! engine (ALSA, gapless joins), resampling, DSP and plugins, ReplayGain, and
//! the analysis behind the visualisers and the seek-bar waveform.
//!
//! Samples travel as `i32` throughout, left-justified (a 16-bit sample is
//! shifted up 16 bits), so bit-perfect output never has to convert formats.

pub mod analysis;
pub mod decoder;
pub mod devices;
pub mod dither;
pub mod dsp;
pub mod engine;
pub mod ladspa;
pub mod mirror;
pub mod pulse;
pub mod replaygain;
pub mod resample;
pub mod waveform;

use crate::util::MS_PER_SEC;

/// The CD rate: a starting value before the first track says otherwise.
pub const CD_RATE_HZ: u32 = 44_100;
/// i32 full scale as a float: samples are i32 internally and f32 (-1..1)
/// for analysis, resampling and float devices.
pub const I32_FULL_SCALE: f32 = 2_147_483_648.0;

/// A left-justified i32 sample as -1..1.
pub fn sample_to_f32(s: i32) -> f32 {
    s as f32 / I32_FULL_SCALE
}

/// A -1..1 float as a left-justified i32 sample (clipped to range).
pub fn f32_to_sample(x: f32) -> i32 {
    (x.clamp(-1.0, 1.0) * I32_FULL_SCALE).clamp(i32::MIN as f32, i32::MAX as f32) as i32
}

/// Decibels to a linear gain factor (-6 dB is about 0.5).
pub fn db_to_gain(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// A linear gain factor in decibels.
pub fn gain_to_db(gain: f64) -> f64 {
    20.0 * gain.log10()
}

/// How many milliseconds `frames` last at `rate_hz` (rounded down). An
/// unknown rate (0) gives 0 rather than a nonsense position.
pub fn frames_to_ms(frames: u64, rate_hz: u32) -> u64 {
    if rate_hz == 0 {
        return 0;
    }
    frames * MS_PER_SEC / u64::from(rate_hz)
}

/// How many frames fit in `ms` at `rate_hz` (rounded down).
pub fn ms_to_frames(ms: u64, rate_hz: u32) -> u64 {
    ms * u64::from(rate_hz) / MS_PER_SEC
}

#[cfg(test)]
mod tests {
    #[test]
    fn frame_and_millisecond_conversions_agree() {
        assert_eq!(super::frames_to_ms(44_100, 44_100), 1_000);
        assert_eq!(super::ms_to_frames(10, 44_100), 441);
        assert_eq!(super::frames_to_ms(super::ms_to_frames(1_234, 96_000), 96_000), 1_234);
        assert_eq!(super::frames_to_ms(5, 0), 0, "an unknown rate gives 0, not a panic");
    }

    #[test]
    fn sample_and_gain_conversions() {
        assert_eq!(super::sample_to_f32(i32::MIN), -1.0);
        assert_eq!(super::f32_to_sample(2.0), i32::MAX);
        assert_eq!(super::f32_to_sample(-1.0), i32::MIN);
        assert!((super::db_to_gain(-6.0206) - 0.5).abs() < 1e-4);
        assert!((super::gain_to_db(super::db_to_gain(-3.5)) + 3.5).abs() < 1e-9);
    }
}
