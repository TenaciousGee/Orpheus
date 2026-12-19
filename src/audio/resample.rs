// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Streaming wrapper around rubato's FFT resampler for devices that cannot run
//! at the source rate. Only used when bit-perfect output is impossible.

use anyhow::Result;
use rubato::{FftFixedIn, Resampler as _};

pub struct Resampler {
    inner: FftFixedIn<f32>,
    channels: usize,
    /// Planar input waiting for a full chunk.
    pending: Vec<Vec<f32>>,
    from: u32,
    to: u32,
}

const CHUNK: usize = 1024;

impl Resampler {
    /// A high-quality resampler between two rates.
    pub fn new(from: u32, to: u32, channels: usize) -> Result<Resampler> {
        let inner = FftFixedIn::<f32>::new(from as usize, to as usize, CHUNK, 2, channels)?;
        Ok(Resampler { inner, channels, pending: vec![Vec::new(); channels], from, to })
    }

    /// Forget buffered audio (after a seek).
    pub fn reset(&mut self) {
        if let Ok(r) = FftFixedIn::<f32>::new(self.from as usize, self.to as usize, CHUNK, 2, self.channels) {
            self.inner = r;
        }
        for p in &mut self.pending {
            p.clear();
        }
    }

    /// Feed interleaved i32 samples; returns whatever output is ready.
    pub fn process(&mut self, interleaved: &[i32]) -> Vec<i32> {
        let ch = self.channels;
        for (i, &s) in interleaved.iter().enumerate() {
            self.pending[i % ch].push(super::sample_to_f32(s));
        }
        let mut out = Vec::new();
        while self.pending[0].len() >= self.inner.input_frames_next() {
            let n = self.inner.input_frames_next();
            let chunk: Vec<Vec<f32>> = self.pending.iter_mut().map(|p| p.drain(..n).collect()).collect();
            match self.inner.process(&chunk, None) {
                Ok(res) => interleave_into(&res, &mut out),
                Err(e) => {
                    log::warn!("resampler: {e}");
                    break;
                }
            }
        }
        out
    }

    /// Pad the tail with silence so the final samples are emitted.
    pub fn flush(&mut self) -> Vec<i32> {
        if self.pending[0].is_empty() {
            return Vec::new();
        }
        let n = self.inner.input_frames_next();
        let real = self.pending[0].len();
        for p in &mut self.pending {
            p.resize(n, 0.0);
        }
        let chunk: Vec<Vec<f32>> = self.pending.iter_mut().map(std::mem::take).collect();
        let mut out = Vec::new();
        if let Ok(res) = self.inner.process(&chunk, None) {
            let keep = (real as u64 * self.to as u64 / self.from as u64) as usize;
            let trimmed: Vec<Vec<f32>> = res
                .into_iter()
                .map(|mut c| {
                    c.truncate(keep);
                    c
                })
                .collect();
            interleave_into(&trimmed, &mut out);
        }
        out
    }
}

fn interleave_into(planar: &[Vec<f32>], out: &mut Vec<i32>) {
    let frames = planar.first().map(|c| c.len()).unwrap_or(0);
    out.reserve(frames * planar.len());
    for f in 0..frames {
        for c in planar {
            out.push(super::f32_to_sample(c[f]));
        }
    }
}
