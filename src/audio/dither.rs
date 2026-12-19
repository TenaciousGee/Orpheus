// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! TPDF (triangular) dither for reducing samples to 16 bits.
//!
//! Truncating to fewer bits turns the rounding error into distortion that
//! follows the music. Adding the difference of two uniform random values
//! (±1 least significant bit, triangular in shape) first makes that error
//! plain, steady noise instead, which is far less audible.

/// One step of 16 bits in the engine's left-justified i32 samples.
pub const LSB_16_IN_I32: f64 = 65_536.0;

/// Xorshift32 shift amounts (Marsaglia's 13, 17, 5 triple): fast and good
/// enough for noise, with no state beyond one word.
const XORSHIFT_A: u32 = 13;
const XORSHIFT_B: u32 = 17;
const XORSHIFT_C: u32 = 5;

/// Any non-zero seed works; xorshift must never start at 0.
pub const DEFAULT_SEED: u32 = 0x00C0_FFEE;

#[derive(Debug, Clone)]
pub struct Tpdf {
    state: u32,
}

impl Default for Tpdf {
    fn default() -> Self {
        Tpdf { state: DEFAULT_SEED }
    }
}

impl Tpdf {
    /// Uniform in 0..=1.
    fn uniform(&mut self) -> f64 {
        let mut x = self.state;
        x ^= x << XORSHIFT_A;
        x ^= x >> XORSHIFT_B;
        x ^= x << XORSHIFT_C;
        self.state = x;
        f64::from(x) / f64::from(u32::MAX)
    }

    /// Triangular noise in -1..=1 (in units of the target's LSB).
    pub fn noise_lsb(&mut self) -> f64 {
        self.uniform() - self.uniform()
    }

    /// Dither and round a left-justified i32 sample to 16-bit precision,
    /// keeping it left-justified (for the engine's 16-bit output).
    pub fn quantise_16_bit(&mut self, x: f64) -> i32 {
        let v = ((x + self.noise_lsb() * LSB_16_IN_I32) / LSB_16_IN_I32).round() * LSB_16_IN_I32;
        v.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    }

    /// Dither a left-justified i32 sample down to an i16 (for WAV streams).
    pub fn quantise_i16(&mut self, sample: i32) -> i16 {
        let v = ((f64::from(sample) + self.noise_lsb() * LSB_16_IN_I32) / LSB_16_IN_I32).round();
        v.clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_within_one_lsb_and_centred() {
        let mut d = Tpdf::default();
        let n: Vec<f64> = (0..20_000).map(|_| d.noise_lsb()).collect();
        assert!(n.iter().all(|v| (-1.0..=1.0).contains(v)));
        let mean = n.iter().sum::<f64>() / n.len() as f64;
        assert!(mean.abs() < 0.02, "mean {mean}");
    }

    #[test]
    fn reduces_to_16_bits() {
        let mut d = Tpdf::default();
        // 0x1234_8000 is halfway between two 16-bit steps: either neighbour is right.
        let q = d.quantise_i16(0x1234_8000);
        assert!(q == 0x1234 || q == 0x1235);
        assert_eq!(d.quantise_16_bit(f64::from(0x1234_0000)) % 65_536, 0);
        assert_eq!(d.quantise_i16(i32::MAX), i16::MAX);
    }
}
