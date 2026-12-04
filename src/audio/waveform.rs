// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Waveform overview for the seek bar, cached on disk.

use crate::model::Track;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

pub const BUCKETS: usize = 1200;

/// Per-bucket (min, max) of the mono mix, in -1..1.
#[derive(Clone, Debug)]
pub struct Waveform {
    pub peaks: Vec<(f32, f32)>,
}

fn cache_path(t: &Track) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.path.hash(&mut h);
    t.start_ms.hash(&mut h);
    t.end_ms.hash(&mut h);
    t.mtime.hash(&mut h);
    crate::config::cache_dir().join("waveforms").join(format!("{:016x}.wf", h.finish()))
}

pub fn load_or_compute(t: &Track) -> anyhow::Result<Waveform> {
    let p = cache_path(t);
    if let Ok(bytes) = std::fs::read(&p) {
        if bytes.len() == BUCKETS * 8 {
            let peaks = bytes
                .chunks_exact(8)
                .map(|c| (f32::from_le_bytes(c[0..4].try_into().unwrap()), f32::from_le_bytes(c[4..8].try_into().unwrap())))
                .collect();
            return Ok(Waveform { peaks });
        }
    }
    let wf = compute(t)?;
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    let mut bytes = Vec::with_capacity(BUCKETS * 8);
    for (a, b) in &wf.peaks {
        bytes.extend_from_slice(&a.to_le_bytes());
        bytes.extend_from_slice(&b.to_le_bytes());
    }
    let _ = std::fs::write(p, bytes);
    Ok(wf)
}

pub fn compute(t: &Track) -> anyhow::Result<Waveform> {
    let mut mins = Vec::new();
    let mut maxs = Vec::new();
    // Gather at a fixed resolution first (256 frames per point), then reduce.
    let mut acc = (f32::MAX, f32::MIN, 0usize);
    super::decoder::for_each_f32(&t.path, t.start_ms, t.end_ms, |spec, block| {
        let ch = spec.channels.max(1) as usize;
        for f in block.chunks_exact(ch) {
            let m = f.iter().sum::<f32>() / ch as f32;
            acc.0 = acc.0.min(m);
            acc.1 = acc.1.max(m);
            acc.2 += 1;
            if acc.2 == 256 {
                mins.push(acc.0);
                maxs.push(acc.1);
                acc = (f32::MAX, f32::MIN, 0);
            }
        }
    })?;
    if acc.2 > 0 {
        mins.push(acc.0);
        maxs.push(acc.1);
    }
    let n = mins.len().max(1);
    let peaks = (0..BUCKETS)
        .map(|b| {
            let i0 = b * n / BUCKETS;
            let i1 = ((b + 1) * n / BUCKETS).max(i0 + 1).min(n);
            if i0 >= mins.len() {
                return (0.0, 0.0);
            }
            let lo = mins[i0..i1].iter().copied().fold(0.0f32, f32::min);
            let hi = maxs[i0..i1].iter().copied().fold(0.0f32, f32::max);
            (lo, hi)
        })
        .collect();
    Ok(Waveform { peaks })
}

/// Render the waveform as an RGBA image in the given colour, at the size it
/// will be shown (in physical pixels), so nothing is lost to scaling.
///
/// Every column covers its whole share of the track (the loudest and quietest
/// points in it), so there are no gaps, and the top and bottom edges are
/// anti-aliased.
pub fn render(wf: &Waveform, w: usize, h: usize, rgba: [u8; 4]) -> Vec<u8> {
    let (w, h) = (w.max(1), h.max(2));
    let mut img = vec![0u8; w * h * 4];
    let n = wf.peaks.len();
    if n == 0 {
        return img;
    }
    let mid = h as f32 / 2.0;
    // Scale each track to its own loudest point, so quiet recordings still
    // fill the bar, then compress gently so quiet passages remain visible.
    let peak = wf.peaks.iter().map(|&(l, u)| l.abs().max(u.abs())).fold(0.0f32, f32::max).max(0.02);
    let gain = 0.96 / peak;
    let shape = |v: f32| {
        let v = (v * gain).clamp(-1.0, 1.0);
        v.signum() * v.abs().powf(0.7)
    };
    let put = |img: &mut Vec<u8>, x: usize, y: usize, a: f32| {
        let o = (y * w + x) * 4;
        let a = (a.clamp(0.0, 1.0) * rgba[3] as f32) as u8;
        if a > img[o + 3] {
            img[o..o + 3].copy_from_slice(&rgba[..3]);
            img[o + 3] = a;
        }
    };
    for x in 0..w {
        let b0 = x * n / w;
        let b1 = ((x + 1) * n / w).max(b0 + 1).min(n);
        let (mut lo, mut hi) = (0.0f32, 0.0f32);
        for &(l, u) in &wf.peaks[b0..b1] {
            lo = lo.min(l);
            hi = hi.max(u);
        }
        // Always at least a hairline, so silence still reads as a line.
        let top = (mid - shape(hi) * (mid - 0.5)).min(mid - 0.5);
        let bot = (mid - shape(lo) * (mid - 0.5)).max(mid + 0.5);
        let (yt, yb) = (top.floor().max(0.0) as usize, (bot.ceil() as usize).min(h));
        for y in yt..yb {
            // Coverage of this pixel row by [top, bot].
            let cov = ((y as f32 + 1.0).min(bot) - (y as f32).max(top)).clamp(0.0, 1.0);
            put(&mut img, x, y, cov);
        }
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_gaps_at_any_width() {
        let wf = Waveform {
            peaks: (0..BUCKETS)
                .map(|i| {
                    let v = 0.2 + 0.6 * ((i as f32) * 0.05).sin().abs();
                    (-v, v)
                })
                .collect(),
        };
        for w in [100usize, 333, 800, 1600, 2400] {
            let img = render(&wf, w, 40, [255, 255, 255, 255]);
            for x in 0..w {
                let mid_row = 20 * w + x;
                assert!(img[mid_row * 4 + 3] > 0, "gap at column {x} of {w}");
            }
        }
    }
}
