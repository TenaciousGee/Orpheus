// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Desktop media controls (MPRIS): what is playing, and commands from the
//! desktop's media widget, media keys, lock screen or phone (KDE Connect).

use super::*;
use crate::online::upnp::TransportState;

/// MPRIS speaks microseconds; Orpheus keeps milliseconds.
const US_PER_MS: i64 = 1_000;
/// Desktop media controls are updated at most this often.
const MPRIS_UPDATE_INTERVAL_MS: u64 = 200;
/// A seek past the end lands this far before it instead, so the track
/// still finishes normally.
const SEEK_END_MARGIN_MS: u64 = 500;
use crate::mpris::{Command, Mpris, State};

impl App {
    pub(super) fn init_mpris(&mut self) {
        let (tx, rx) = crossbeam_channel::unbounded();
        self.mpris = Mpris::start(tx);
        self.mpris_rx = Some(rx);
    }

    /// Called from the UI timer: run the desktop's commands and publish our state.
    pub(super) fn tick_mpris(&mut self) {
        let cmds: Vec<Command> = self.mpris_rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for c in cmds {
            self.mpris_command(c);
        }
        if self.mpris.is_none() || self.mpris_last.elapsed() < Duration::from_millis(MPRIS_UPDATE_INTERVAL_MS) {
            return;
        }
        self.mpris_last = Instant::now();
        let (state, pos) = self.mpris_state();
        if let Some(m) = self.mpris.as_mut() {
            m.update(state, pos);
        }
    }

    fn mpris_command(&mut self, c: Command) {
        let playing = self.is_playing();
        let paused = self.is_paused();
        match c {
            Command::PlayPause => self.play_pause(),
            Command::Play if !playing || paused => self.play_pause(),
            Command::Pause if playing && !paused => self.play_pause(),
            Command::Play | Command::Pause => {}
            Command::Stop => self.stop(),
            Command::Next => self.next(true),
            Command::Previous => self.prev(),
            Command::Seek(off) => {
                let (pos, dur) = self.position_and_duration();
                let target = (pos as i64 + off / US_PER_MS).clamp(0, dur.saturating_sub(SEEK_END_MARGIN_MS) as i64) as u64;
                self.seek_ms(target);
            }
            Command::SetPosition(id, us) => {
                if self.now.as_ref().map(|t| t.id) == Some(id) && us >= 0 {
                    self.seek_ms((us / 1000) as u64);
                }
            }
            Command::Volume(v) => {
                if self.volume_enabled() {
                    self.ui.set_volume(v as f32);
                    self.set_volume(v as f32);
                }
            }
            Command::Shuffle(s) => {
                if s != self.queue.shuffle {
                    self.queue.set_shuffle(s);
                    self.settings.shuffle = s;
                    self.after_queue_change();
                }
            }
            Command::Loop(l) => {
                self.queue.repeat = match l.as_str() {
                    "Track" => RepeatMode::One,
                    "Playlist" => RepeatMode::All,
                    _ => RepeatMode::Off,
                };
                self.settings.repeat = self.queue.repeat;
                self.after_queue_change();
            }
            Command::Raise => {
                crate::util::log_failure("raising the window", self.ui.show());
                self.ui.window().set_minimized(false);
            }
            Command::Quit => {
                self.shutdown();
                crate::util::log_failure("quit", slint::quit_event_loop());
            }
        }
    }

    fn mpris_state(&self) -> (State, i64) {
        let playing = self.is_playing();
        let paused = self.is_paused();
        let (pos, dur) = self.position_and_duration();
        let mut s = State {
            status: if !playing || self.now.is_none() {
                "Stopped"
            } else if paused {
                "Paused"
            } else {
                "Playing"
            }
            .into(),
            volume: self.settings.volume as f64,
            shuffle: self.queue.shuffle,
            loop_status: match self.queue.repeat {
                RepeatMode::Off => "None",
                RepeatMode::All => "Playlist",
                RepeatMode::One => "Track",
            }
            .into(),
            can_next: self.queue.peek_next().is_some(),
            can_prev: self.now.is_some(),
            can_seek: self.now.is_some(),
            volume_enabled: self.volume_enabled(),
            ..Default::default()
        };
        if let Some(t) = &self.now {
            s.track_id = Some(t.id);
            s.title = t.display_title().to_string();
            s.artists = vec![t.display_artist().to_string()];
            s.album = t.album.clone();
            if !t.album_artist.is_empty() {
                s.album_artists = vec![t.album_artist.clone()];
            }
            s.track_number = t.track_no.map(|n| n as i32);
            s.length_us = dur as i64 * US_PER_MS;
            s.art_url = self.mpris_art.clone();
            s.url = url::Url::from_file_path(&t.path).map(|u| u.to_string()).unwrap_or_default();
            s.rating = Some(f64::from(t.rating) / f64::from(crate::library::MAX_RATING_STARS));
        }
        (s, pos as i64 * US_PER_MS)
    }

    fn position_and_duration(&self) -> (u64, u64) {
        if self.remote_tx.is_some() {
            let pos = self.remote_clock.estimate(Instant::now()).unwrap_or(self.remote_state.position_ms);
            let dur = if self.remote_state.duration_ms > 0 {
                self.remote_state.duration_ms
            } else {
                self.now.as_ref().map(|t| t.duration_ms).unwrap_or(0)
            };
            (pos, dur)
        } else {
            let sh = &self.engine.shared;
            let dur = sh.duration_ms.load(Ordering::Relaxed);
            (sh.position_ms.load(Ordering::Relaxed), if dur > 0 { dur } else { self.now.as_ref().map(|t| t.duration_ms).unwrap_or(0) })
        }
    }

    pub(super) fn is_paused(&self) -> bool {
        if self.remote_tx.is_some() {
            self.remote_state.state == TransportState::Paused
        } else {
            self.engine.shared.paused.load(Ordering::Relaxed)
        }
    }

    fn volume_enabled(&self) -> bool {
        self.ui.get_volume_enabled()
    }

    /// Cover art for the desktop: written to a small PNG it can show.
    pub(super) fn publish_mpris_art(&mut self, id: TrackId, art: Option<(u32, u32, Vec<u8>)>) {
        if self.mpris.is_none() {
            return;
        }
        let dir = crate::config::cache_folder(crate::config::Cache::MediaControlArt);
        let path = dir.join(format!("{id}.png"));
        self.mpris_art = match &art {
            Some(_) => url::Url::from_file_path(&path).map(|u| u.to_string()).unwrap_or_default(),
            None => String::new(),
        };
        if let Some((w, h, px)) = art {
            std::thread::spawn(move || {
                if let Err(e) = write_media_control_art(&dir, &path, w, h, px) {
                    log::warn!("cover for media controls: {e:#}");
                }
            });
        }
    }
}

/// Save the current cover as a PNG for the desktop's media controls,
/// removing older ones. Written to a temporary name first, so the desktop
/// never reads a half-written file.
fn write_media_control_art(dir: &std::path::Path, path: &std::path::Path, w: u32, h: u32, px: Vec<u8>) -> anyhow::Result<()> {
    use anyhow::Context;
    for e in std::fs::read_dir(dir)?.flatten() {
        if e.path() != path {
            std::fs::remove_file(e.path()).with_context(|| format!("removing {}", e.path().display()))?;
        }
    }
    let img = image::RgbaImage::from_raw(w, h, px).context("cover has the wrong size")?;
    let tmp = path.with_extension("tmp");
    img.save_with_format(&tmp, image::ImageFormat::Png).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("renaming to {}", path.display()))?;
    Ok(())
}
