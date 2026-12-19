// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Core data types shared across the application.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "flac", "mp3", "m4a", "mp4", "aac", "alac", "ogg", "oga", "opus", "wv", "wav", "wave", "aif", "aiff", "aifc", "caf", "mka", "webm",
    "ape", "mpc",
];

/// Does the file's extension say it's a format Orpheus plays?
pub fn is_audio_file(p: &std::path::Path) -> bool {
    AUDIO_EXTENSIONS.contains(&crate::util::extension_lower(p).as_str())
}

pub type TrackId = i64;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    /// Physical audio file.
    pub path: PathBuf,
    /// Set for tracks that come from a CUE sheet (external `.cue` path, or the
    /// audio path itself for embedded sheets).
    pub cue_path: Option<PathBuf>,
    pub cue_index: Option<u32>,
    pub start_ms: u64,
    pub end_ms: Option<u64>,

    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub mood: String,
    pub bpm: Option<f32>,
    pub year: Option<i32>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,

    pub duration_ms: u64,
    pub sample_rate: u32,
    pub bits: Option<u32>,
    pub channels: u16,
    pub codec: String,
    pub bitrate_kbps: Option<u32>,

    pub rg_track_gain: Option<f32>,
    pub rg_track_peak: Option<f32>,
    pub rg_album_gain: Option<f32>,
    pub rg_album_peak: Option<f32>,

    pub rating: u8,
    pub play_count: u32,
    pub loved: bool,
    pub last_played: Option<i64>,
    pub added: i64,
    pub mtime: i64,
    pub root: String,
    /// The file has gone (found missing by the last scan, or when played).
    #[serde(default)]
    pub missing: bool,
}

impl Track {
    /// The artist to show: the track artist, else the album artist, else "Unknown Artist".
    pub fn display_artist(&self) -> &str {
        if !self.artist.is_empty() {
            &self.artist
        } else if !self.album_artist.is_empty() {
            &self.album_artist
        } else {
            "Unknown Artist"
        }
    }

    /// The title to show: the tag, else the file name.
    pub fn display_title(&self) -> String {
        if self.title.is_empty() {
            self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            self.title.clone()
        }
    }

    /// The artist the library tree files this track under (album artist first, so compilations stay together).
    pub fn group_artist(&self) -> &str {
        if !self.album_artist.is_empty() {
            &self.album_artist
        } else {
            self.display_artist()
        }
    }

    /// "FLAC 24/96" style label for the track list.
    pub fn format_badge(&self) -> String {
        let mut s = self.codec.to_uppercase();
        if let Some(b) = self.bits {
            s.push_str(&format!(" {}/{}", b, khz(self.sample_rate)));
        } else if self.sample_rate > 0 {
            s.push_str(&format!(" {}", khz(self.sample_rate)));
            if let Some(k) = self.bitrate_kbps {
                s.push_str(&format!(" {k}k"));
            }
        }
        s
    }
}

pub const HZ_PER_KHZ: u32 = 1_000;

/// A sample rate in kHz as people write it: "44.1", "96".
pub fn khz(rate_hz: u32) -> String {
    if rate_hz.is_multiple_of(HZ_PER_KHZ) {
        format!("{}", rate_hz / HZ_PER_KHZ)
    } else {
        format!("{:.1}", rate_hz as f32 / HZ_PER_KHZ as f32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    /// The repeat button cycles Off, All, One, Off.
    pub fn next(self) -> RepeatMode {
        match self {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PlaybackMode {
    /// The current playlist drives playback; the queue is consulted first.
    #[default]
    PlaylistLed,
    /// The queue drives playback; optionally falls back to the playlist.
    QueueLed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ReplayGainMode {
    Off,
    Track,
    Album,
    /// Album gain when playing an album in order, track gain otherwise.
    #[default]
    Auto,
}
