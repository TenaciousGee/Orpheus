// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! ReplayGain 2.0: EBU R128 integrated loudness with a -18 LUFS reference.

use crate::config::ReplayGainSettings;
use crate::model::{ReplayGainMode, Track};
use anyhow::Result;
use ebur128::{EbuR128, Mode};

pub const REFERENCE_LUFS: f64 = -18.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gain {
    pub gain_db: f32,
    pub peak: f32,
}

pub struct TrackScan {
    pub id: i64,
    pub gain: Gain,
    meter: EbuR128,
}

/// Measure one track (or CUE range).
pub fn scan_track(t: &Track) -> Result<TrackScan> {
    // The decoder calls back once per block and can't be stopped early, so
    // the first measuring error is kept and returned after it finishes.
    let mut meter: Option<EbuR128> = None;
    let mut failure: Option<ebur128::Error> = None;
    super::decoder::for_each_f32(&t.path, t.start_ms, t.end_ms, |spec, block| {
        if failure.is_some() {
            return;
        }
        if meter.is_none() {
            match EbuR128::new(u32::from(spec.channels), spec.rate, Mode::I | Mode::SAMPLE_PEAK) {
                Ok(m) => meter = Some(m),
                Err(e) => {
                    failure = Some(e);
                    return;
                }
            }
        }
        if let Some(Err(e)) = meter.as_mut().map(|m| m.add_frames_f32(block)) {
            failure = Some(e);
        }
    })?;
    if let Some(e) = failure {
        return Err(anyhow::anyhow!("measuring loudness: {e}"));
    }
    let meter = meter.ok_or_else(|| anyhow::anyhow!("no audio decoded"))?;
    let lufs = meter.loudness_global()?;
    let ch = meter.channels();
    let peak = (0..ch).map(|c| meter.sample_peak(c)).collect::<Result<Vec<f64>, _>>()?.into_iter().fold(0.0f64, f64::max);
    Ok(TrackScan { id: t.id, gain: Gain { gain_db: (REFERENCE_LUFS - lufs) as f32, peak: peak as f32 }, meter })
}

/// Measure an album: per-track gains plus the album gain over all of them.
pub fn scan_album(tracks: &[Track], mut progress: impl FnMut(usize)) -> Result<(Vec<TrackScan>, Gain)> {
    let mut scans = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        match scan_track(t) {
            Ok(s) => scans.push(s),
            Err(e) => log::warn!("ReplayGain scan failed for {}: {e:#}", t.path.display()),
        }
        progress(i + 1);
    }
    let album_lufs = EbuR128::loudness_global_multiple(scans.iter().map(|s| &s.meter))?;
    let album_peak = scans.iter().map(|s| s.gain.peak).fold(0.0f32, f32::max);
    Ok((scans, Gain { gain_db: (REFERENCE_LUFS - album_lufs) as f32, peak: album_peak }))
}

/// Linear gain to apply for a track given the user's settings.
pub fn playback_gain(t: &Track, s: &ReplayGainSettings, album_context: bool) -> f32 {
    let pick = |album: bool| -> Option<(f32, Option<f32>)> {
        if album {
            t.rg_album_gain.map(|g| (g, t.rg_album_peak)).or_else(|| t.rg_track_gain.map(|g| (g, t.rg_track_peak)))
        } else {
            t.rg_track_gain.map(|g| (g, t.rg_track_peak)).or_else(|| t.rg_album_gain.map(|g| (g, t.rg_album_peak)))
        }
    };
    let chosen = match s.mode {
        ReplayGainMode::Off => return 1.0,
        ReplayGainMode::Track => pick(false),
        ReplayGainMode::Album => pick(true),
        ReplayGainMode::Auto => pick(album_context),
    };
    let (db, peak) = match chosen {
        Some((g, p)) => (g + s.preamp_db, p),
        None => (s.fallback_db, None),
    };
    let mut lin = super::db_to_gain(f64::from(db)) as f32;
    if s.prevent_clipping {
        if let Some(p) = peak.filter(|&p| p > 0.0) {
            lin = lin.min(1.0 / p);
        }
    }
    lin
}

/// Write ReplayGain tags into the file (not used for CUE tracks).
pub fn write_tags(t: &Track, track: Gain, album: Option<Gain>) -> Result<()> {
    use lofty::config::WriteOptions;
    use lofty::prelude::*;
    let mut tagged = lofty::read_from_path(&t.path)?;
    let tag = match tagged.primary_tag_mut() {
        Some(t) => t,
        None => {
            let tt = tagged.primary_tag_type();
            tagged.insert_tag(lofty::tag::Tag::new(tt));
            tagged.primary_tag_mut().expect("the primary tag was just inserted")
        }
    };
    tag.insert_text(ItemKey::ReplayGainTrackGain, format!("{:.2} dB", track.gain_db));
    tag.insert_text(ItemKey::ReplayGainTrackPeak, format!("{:.6}", track.peak));
    if let Some(a) = album {
        tag.insert_text(ItemKey::ReplayGainAlbumGain, format!("{:.2} dB", a.gain_db));
        tag.insert_text(ItemKey::ReplayGainAlbumPeak, format!("{:.6}", a.peak));
    }
    tag.save_to_path(&t.path, WriteOptions::default())?;
    Ok(())
}

/// Parse a gain tag such as "-6.50 dB" (the unit is optional).
pub fn parse_gain(s: &str) -> Option<f32> {
    s.trim().trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace()).trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_gain_strings() {
        assert_eq!(parse_gain("-6.52 dB"), Some(-6.52));
        assert_eq!(parse_gain("+1.20dB"), Some(1.2));
        assert_eq!(parse_gain("0.988"), Some(0.988));
    }

    #[test]
    fn clip_prevention_limits_gain() {
        let t = Track { rg_track_gain: Some(6.0), rg_track_peak: Some(0.9), ..Default::default() };
        let s = ReplayGainSettings { mode: ReplayGainMode::Track, ..Default::default() };
        let g = playback_gain(&t, &s, false);
        assert!((g - 1.0 / 0.9).abs() < 1e-4);
    }

    #[test]
    fn album_context_prefers_album_gain() {
        let t = Track { rg_track_gain: Some(-3.0), rg_album_gain: Some(-6.0), ..Default::default() };
        let s = ReplayGainSettings { mode: ReplayGainMode::Auto, prevent_clipping: false, ..Default::default() };
        assert!((playback_gain(&t, &s, true) - 10f32.powf(-6.0 / 20.0)).abs() < 1e-5);
        assert!((playback_gain(&t, &s, false) - 10f32.powf(-3.0 / 20.0)).abs() < 1e-5);
    }
}
