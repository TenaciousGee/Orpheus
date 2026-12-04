// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Core data types shared across the application.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "flac", "mp3", "m4a", "mp4", "aac", "alac", "ogg", "oga", "opus", "wv", "wav", "wave", "aif", "aiff", "aifc", "caf", "mka", "webm",
    "ape", "mpc",
];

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
    pub fn display_artist(&self) -> &str {
        if !self.artist.is_empty() {
            &self.artist
        } else if !self.album_artist.is_empty() {
            &self.album_artist
        } else {
            "Unknown Artist"
        }
    }

    pub fn display_title(&self) -> String {
        if self.title.is_empty() {
            self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            self.title.clone()
        }
    }

    pub fn group_artist(&self) -> &str {
        if !self.album_artist.is_empty() {
            &self.album_artist
        } else {
            self.display_artist()
        }
    }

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

pub fn khz(rate: u32) -> String {
    if rate % 1000 == 0 {
        format!("{}", rate / 1000)
    } else {
        format!("{:.1}", rate as f32 / 1000.0)
    }
}

pub fn fmt_time(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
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
