// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Visuals for network players.
//!
//! A Sonos or UPnP player decodes the music itself, so Orpheus never sees the
//! samples it plays. To keep the visualisers alive, a mirror decodes the same
//! track silently here and releases samples in step with the player's reported
//! position. Players report position in whole seconds, so `RemoteClock` watches
//! for the moment the seconds tick over to pin the estimate down more closely.

use super::decoder::Decoder;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Samples are released this far ahead of the estimate, to cover polling jitter.
const LEAD_MS: u64 = 40;

struct Shared {
    target_ms: AtomicU64,
    rate: AtomicU32,
    stop: AtomicBool,
    failed: AtomicBool,
    /// Linear gain applied to the mirrored samples (f32 bits).
    gain: AtomicU32,
}

pub struct Mirror {
    shared: Arc<Shared>,
    cons: rtrb::Consumer<f32>,
    pub key: String,
}

impl Mirror {
    /// Start mirroring `path` (or a CUE range of it) from `start_ms` into the track.
    pub fn start(path: PathBuf, start_ms: u64, end_ms: Option<u64>, key: String) -> Mirror {
        let shared = Arc::new(Shared {
            target_ms: AtomicU64::new(0),
            rate: AtomicU32::new(44100),
            stop: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            gain: AtomicU32::new(1.0f32.to_bits()),
        });
        let (mut prod, cons) = rtrb::RingBuffer::<f32>::new(192_000 * 2);
        let sh = shared.clone();
        std::thread::Builder::new()
            .name("orpheus-mirror".into())
            .spawn(move || {
                let mut dec = match Decoder::open(&path, start_ms, end_ms) {
                    Ok(d) => d,
                    Err(e) => {
                        log::info!("visual mirror: {e:#}");
                        sh.failed.store(true, Ordering::Relaxed);
                        return;
                    }
                };
                let spec = dec.spec();
                let ch = spec.channels.max(1) as usize;
                let rate = spec.rate.max(1);
                sh.rate.store(rate, Ordering::Relaxed);
                // Position released so far: a seek point plus frames since it.
                let mut base_ms: u64 = 0;
                let mut frames: u64 = 0;
                let done = |base: u64, f: u64| base + f * 1000 / rate as u64;
                let mut pending: Vec<i32> = Vec::new();
                while !sh.stop.load(Ordering::Relaxed) {
                    let target = sh.target_ms.load(Ordering::Relaxed);
                    // A seek on the player, or we fell far behind: jump.
                    let done_ms = done(base_ms, frames);
                    if target + 1500 < done_ms || target > done_ms + 3000 {
                        if dec.seek_ms(target).is_ok() {
                            base_ms = target;
                            frames = 0;
                            pending.clear();
                        }
                    }
                    let want = target + LEAD_MS;
                    let mut progressed = false;
                    while done(base_ms, frames) < want && !sh.stop.load(Ordering::Relaxed) {
                        if pending.is_empty() {
                            match dec.next_block() {
                                Ok(Some(b)) => pending = b,
                                _ => break,
                            }
                        }
                        // Release only up to the wanted position.
                        let frames_left = pending.len() / ch;
                        let frames_wanted = (((want - done(base_ms, frames)) * rate as u64) / 1000).max(1) as usize;
                        let n = frames_left.min(frames_wanted);
                        if prod.slots() < n * 2 {
                            break;
                        }
                        let g = f32::from_bits(sh.gain.load(Ordering::Relaxed)) / 2_147_483_648.0;
                        for f in 0..n {
                            let l = pending[f * ch];
                            let r = pending[f * ch + if ch > 1 { 1 } else { 0 }];
                            let _ = prod.push(l as f32 * g);
                            let _ = prod.push(r as f32 * g);
                        }
                        pending.drain(..n * ch);
                        frames += n as u64;
                        progressed = true;
                    }
                    if !progressed {
                        std::thread::sleep(Duration::from_millis(8));
                    }
                }
            })
            .ok();
        Mirror { shared, cons, key }
    }

    /// Tell the mirror where the player is now (ms into the track).
    pub fn set_position(&self, ms: u64) {
        self.shared.target_ms.store(ms, Ordering::Relaxed);
    }

    pub fn set_gain(&self, g: f32) {
        self.shared.gain.store(g.to_bits(), Ordering::Relaxed);
    }

    pub fn rate(&self) -> u32 {
        self.shared.rate.load(Ordering::Relaxed)
    }

    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Relaxed)
    }

    /// Everything released since the last call, as interleaved stereo.
    pub fn drain(&mut self, out: &mut Vec<f32>) {
        let n = self.cons.slots();
        if let Ok(chunk) = self.cons.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            out.extend_from_slice(a);
            out.extend_from_slice(b);
            chunk.commit_all();
        }
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

/// Smooth position estimate from a player that reports whole seconds.
#[derive(Default)]
pub struct RemoteClock {
    anchor: Option<(u64, Instant)>,
    last_reported: Option<u64>,
    running: bool,
}

impl RemoteClock {
    /// Feed a status report: position in ms and whether the player is playing.
    pub fn report(&mut self, pos_ms: u64, playing: bool, now: Instant) {
        let est = self.estimate(now);
        let changed = self.last_reported != Some(pos_ms);
        self.last_reported = Some(pos_ms);
        if !playing {
            self.anchor = Some((pos_ms, now));
            self.running = false;
            return;
        }
        let resumed = !self.running;
        self.running = true;
        match est {
            // The reported second just ticked over: this is the most accurate moment.
            Some(e) if changed && !resumed && e.abs_diff(pos_ms) < 1500 => self.anchor = Some((pos_ms, now)),
            // Within the same reported second: trust the running estimate unless it drifted out.
            Some(e) if !resumed && e >= pos_ms && e < pos_ms + 1100 => {}
            _ => self.anchor = Some((pos_ms, now)),
        }
    }

    pub fn estimate(&self, now: Instant) -> Option<u64> {
        let (p, t) = self.anchor?;
        Some(if self.running { p + now.saturating_duration_since(t).as_millis() as u64 } else { p })
    }

    pub fn reset(&mut self) {
        *self = RemoteClock::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_locks_onto_second_boundaries() {
        let t0 = Instant::now();
        let ms = |m: u64| t0 + Duration::from_millis(m);
        let mut c = RemoteClock::default();
        // The player is really at 10.6 s when first polled; it reports "10 s".
        c.report(10_000, true, ms(0));
        // Polls a quarter of a second apart; the second ticks over at real 11.0 s (t = 400 ms).
        c.report(10_000, true, ms(250));
        c.report(11_000, true, ms(400));
        // At t = 1000 ms the player is really at 11.6 s.
        let e = c.estimate(ms(1000)).unwrap();
        assert!(e.abs_diff(11_600) <= 10, "estimate {e}");
        // Paused holds still; seeking re-anchors.
        c.report(11_600, false, ms(1000));
        assert_eq!(c.estimate(ms(3000)), Some(11_600));
        c.report(60_000, true, ms(3000));
        assert_eq!(c.estimate(ms(3500)), Some(60_500));
    }
}
