// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! MPRIS 2 over D-Bus: lets the desktop (KDE Plasma's media controls, the
//! GNOME top bar, lock screens, keyboard media keys, KDE Connect and so on)
//! see what Orpheus is playing and control it.
//!
//! The D-Bus side runs on zbus's own thread. Commands come back to the app
//! through a channel; the app pushes its state here, and changes are
//! announced with `PropertiesChanged` (and `Seeked` for jumps in position).

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;
use zbus::blocking::Connection;
use zbus::interface;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

/// Volume changes smaller than this aren't announced.
const VOLUME_EPSILON: f64 = 1e-4;
/// A position this far from where steady playback would be is a seek, and
/// is announced with the Seeked signal (normal progress never is).
const SEEK_DETECT_US: i64 = 1_500_000;
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

/// What the desktop asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    /// Relative, in microseconds.
    Seek(i64),
    /// Absolute position (µs) within the given track.
    SetPosition(i64, i64),
    Volume(f64),
    Shuffle(bool),
    /// "None", "Track" or "Playlist".
    Loop(String),
    Raise,
    Quit,
}

/// The player's state as the desktop sees it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    /// "Playing", "Paused" or "Stopped".
    pub status: String,
    pub track_id: Option<i64>,
    pub title: String,
    pub artists: Vec<String>,
    pub album: String,
    pub album_artists: Vec<String>,
    pub track_number: Option<i32>,
    pub length_us: i64,
    pub art_url: String,
    pub url: String,
    pub rating: Option<f64>,
    pub volume: f64,
    pub shuffle: bool,
    pub loop_status: String,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    pub volume_enabled: bool,
}

struct Shared {
    state: State,
    position_us: i64,
}

type Tx = crossbeam_channel::Sender<Command>;

struct Root {
    tx: Tx,
}

#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        crate::util::send_or_drop(&self.tx, Command::Raise);
    }
    fn quit(&self) {
        crate::util::send_or_drop(&self.tx, Command::Quit);
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> String {
        "Orpheus".into()
    }
    /// Lets the desktop find our icon and name.
    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        crate::APP_ID.into()
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec!["file".into()]
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        ["audio/flac", "audio/mpeg", "audio/mp4", "audio/ogg", "audio/opus", "audio/x-wavpack", "audio/wav", "audio/aiff", "audio/x-ape"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }
}

struct Player {
    tx: Tx,
    shared: Arc<Mutex<Shared>>,
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) {
        crate::util::send_or_drop(&self.tx, Command::Next);
    }
    fn previous(&self) {
        crate::util::send_or_drop(&self.tx, Command::Previous);
    }
    fn pause(&self) {
        crate::util::send_or_drop(&self.tx, Command::Pause);
    }
    fn play_pause(&self) {
        crate::util::send_or_drop(&self.tx, Command::PlayPause);
    }
    fn stop(&self) {
        crate::util::send_or_drop(&self.tx, Command::Stop);
    }
    fn play(&self) {
        crate::util::send_or_drop(&self.tx, Command::Play);
    }
    fn seek(&self, offset: i64) {
        crate::util::send_or_drop(&self.tx, Command::Seek(offset));
    }
    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        if let Some(id) = parse_track_path(track_id.as_str()) {
            crate::util::send_or_drop(&self.tx, Command::SetPosition(id, position));
        }
    }
    fn open_uri(&self, _uri: &str) {}

    #[zbus(property)]
    fn playback_status(&self) -> String {
        let s = &self.shared.lock().state.status;
        if s.is_empty() {
            "Stopped".into()
        } else {
            s.clone()
        }
    }
    #[zbus(property)]
    fn loop_status(&self) -> String {
        let l = &self.shared.lock().state.loop_status;
        if l.is_empty() {
            "None".into()
        } else {
            l.clone()
        }
    }
    #[zbus(property)]
    fn set_loop_status(&self, v: String) {
        crate::util::send_or_drop(&self.tx, Command::Loop(v));
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn set_rate(&self, _v: f64) {}
    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.shared.lock().state.shuffle
    }
    #[zbus(property)]
    fn set_shuffle(&self, v: bool) {
        crate::util::send_or_drop(&self.tx, Command::Shuffle(v));
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        metadata(&self.shared.lock().state)
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.shared.lock().state.volume
    }
    #[zbus(property)]
    fn set_volume(&self, v: f64) {
        crate::util::send_or_drop(&self.tx, Command::Volume(v.clamp(0.0, 1.0)));
    }
    /// Read on demand, so not announced as it changes (as MPRIS intends).
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.shared.lock().position_us
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.shared.lock().state.can_next
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.shared.lock().state.can_prev
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.shared.lock().state.can_seek
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

fn track_path(id: Option<i64>) -> String {
    match id {
        Some(id) => format!("/org/orpheus/Orpheus/track/{id}"),
        None => "/org/mpris/MediaPlayer2/TrackList/NoTrack".into(),
    }
}

fn parse_track_path(p: &str) -> Option<i64> {
    p.strip_prefix("/org/orpheus/Orpheus/track/")?.parse().ok()
}

fn owned(v: Value<'_>) -> OwnedValue {
    OwnedValue::try_from(v).expect("plain values convert")
}

fn metadata(s: &State) -> HashMap<String, OwnedValue> {
    let mut m = HashMap::new();
    let path = track_path(s.track_id);
    m.insert("mpris:trackid".into(), owned(Value::from(ObjectPath::try_from(path.as_str()).expect("valid path"))));
    if s.track_id.is_none() {
        return m;
    }
    if s.length_us > 0 {
        m.insert("mpris:length".into(), owned(Value::from(s.length_us)));
    }
    if !s.title.is_empty() {
        m.insert("xesam:title".into(), owned(Value::from(s.title.clone())));
    }
    if !s.artists.is_empty() {
        m.insert("xesam:artist".into(), owned(Value::from(s.artists.clone())));
    }
    if !s.album.is_empty() {
        m.insert("xesam:album".into(), owned(Value::from(s.album.clone())));
    }
    if !s.album_artists.is_empty() {
        m.insert("xesam:albumArtist".into(), owned(Value::from(s.album_artists.clone())));
    }
    if let Some(n) = s.track_number {
        m.insert("xesam:trackNumber".into(), owned(Value::from(n)));
    }
    if !s.art_url.is_empty() {
        m.insert("mpris:artUrl".into(), owned(Value::from(s.art_url.clone())));
    }
    if !s.url.is_empty() {
        m.insert("xesam:url".into(), owned(Value::from(s.url.clone())));
    }
    if let Some(r) = s.rating {
        m.insert("xesam:userRating".into(), owned(Value::from(r)));
    }
    m
}

pub struct Mpris {
    conn: Connection,
    shared: Arc<Mutex<Shared>>,
    last_pos: (i64, std::time::Instant),
}

impl Mpris {
    /// Register on the session bus. `None` when there is no session bus (or
    /// another Orpheus already holds the name).
    pub fn start(tx: Tx) -> Option<Mpris> {
        let shared = Arc::new(Mutex::new(Shared { state: State::default(), position_us: 0 }));
        let name = format!("org.mpris.MediaPlayer2.{}", crate::MPRIS_NAME);
        let conn = zbus::blocking::connection::Builder::session()
            .and_then(|b| b.name(name.as_str()))
            .and_then(|b| b.serve_at(PATH, Root { tx: tx.clone() }))
            .and_then(|b| b.serve_at(PATH, Player { tx, shared: shared.clone() }))
            .and_then(|b| b.build());
        match conn {
            Ok(conn) => {
                log::info!("MPRIS: registered as {name}");
                Some(Mpris { conn, shared, last_pos: (0, std::time::Instant::now()) })
            }
            Err(e) => {
                log::info!("MPRIS not available: {e}");
                None
            }
        }
    }

    /// Push the current state; changed properties are announced.
    pub fn update(&mut self, state: State, position_us: i64) {
        let (changed, playing) = {
            let mut sh = self.shared.lock();
            sh.position_us = position_us;
            let old = std::mem::replace(&mut sh.state, state);
            let new = &sh.state;
            let mut c: HashMap<&'static str, OwnedValue> = HashMap::new();
            if old.status != new.status {
                c.insert("PlaybackStatus", owned(Value::from(new.status.clone())));
            }
            if old.track_id != new.track_id
                || old.title != new.title
                || old.artists != new.artists
                || old.album != new.album
                || old.art_url != new.art_url
                || old.length_us != new.length_us
                || old.rating != new.rating
            {
                let md = metadata(new);
                c.insert("Metadata", owned(Value::from(md)));
            }
            if (old.volume - new.volume).abs() > VOLUME_EPSILON {
                c.insert("Volume", owned(Value::from(new.volume)));
            }
            if old.shuffle != new.shuffle {
                c.insert("Shuffle", owned(Value::from(new.shuffle)));
            }
            if old.loop_status != new.loop_status {
                c.insert("LoopStatus", owned(Value::from(new.loop_status.clone())));
            }
            if old.can_next != new.can_next {
                c.insert("CanGoNext", owned(Value::from(new.can_next)));
            }
            if old.can_prev != new.can_prev {
                c.insert("CanGoPrevious", owned(Value::from(new.can_prev)));
            }
            if old.can_seek != new.can_seek {
                c.insert("CanSeek", owned(Value::from(new.can_seek)));
            }
            let track_changed = old.track_id != new.track_id;
            (if c.is_empty() { None } else { Some((c, track_changed)) }, new.status == "Playing")
        };
        if let Some((c, track_changed)) = changed {
            let body = (PLAYER_IFACE, c, Vec::<&str>::new());
            if let Err(e) = self.conn.emit_signal(None::<&str>, PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", &body) {
                log::debug!("MPRIS signal: {e}");
            }
            if track_changed {
                self.last_pos = (position_us, std::time::Instant::now());
            }
        }
        // Tell the desktop about jumps in position (seeks), not normal progress.
        let expected = self.last_pos.0 + if playing { self.last_pos.1.elapsed().as_micros() as i64 } else { 0 };
        if (position_us - expected).abs() > SEEK_DETECT_US {
            if let Err(e) = self.conn.emit_signal(None::<&str>, PATH, PLAYER_IFACE, "Seeked", &(position_us,)) {
                log::debug!("mpris: Seeked signal: {e}");
            }
        }
        self.last_pos = (position_us, std::time::Instant::now());
    }
}

#[allow(dead_code)]
const _ROOT: &str = ROOT_IFACE;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_and_track_paths() {
        assert_eq!(parse_track_path(&track_path(Some(42))), Some(42));
        let s = State {
            track_id: Some(7),
            title: "Pulse Width".into(),
            artists: vec!["Kova".into()],
            length_us: 38_000_000,
            ..Default::default()
        };
        let m = metadata(&s);
        assert!(m.contains_key("mpris:trackid"));
        assert!(m.contains_key("xesam:title"));
        assert!(m.contains_key("mpris:length"));
        assert_eq!(metadata(&State::default()).len(), 1);
    }
}
