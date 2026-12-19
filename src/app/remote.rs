// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Keeping in step with a network player, and remembering a volume per output.

use super::copy;
use crate::online::upnp::TransportState;

/// After the user moves the volume slider, the player's reports are ignored
/// for this long (they lag behind and would pull the slider back).
const OWN_VOLUME_CHANGE_MS: u64 = 2_500;
/// Smaller differences between the player's volume and ours are noise.
const VOLUME_CHANGE_EPSILON: f32 = 0.005;
/// A player that stops within this of the end has finished the track
/// (players report position in whole seconds, and late).
const NEAR_END_MS: u64 = 6_000;
/// A stop soon after a seek is the player re-buffering, not the track ending.
const SEEK_SETTLE_SECS: u64 = 6;
/// The first time a network player is used, its volume starts no higher
/// than this, in case it's a loud room.
const FIRST_NETWORK_VOLUME_MAX: f32 = 0.3;
use super::*;

impl App {
    /// A status reply from the network player (already checked to be current).
    pub(super) fn on_remote_status(&mut self, r: Result<RemoteStatus, String>) {
        let s = match r {
            Ok(s) => s,
            Err(e) => {
                self.status(&copy::network_player_error(e));
                return;
            }
        };
        // The player moved on to the next track we queued with it: follow.
        let now_id = self.now.as_ref().map(|t| t.id);
        if let (Some(rid), Some(cur)) = (s.track_id, now_id) {
            if rid != cur && self.queue.peek_next() == Some(rid) && s.state != TransportState::Stopped {
                crate::util::log_failure("record play", self.lib.record_play(cur));
                self.after_stats_change(cur);
                self.queue.advance(false);
                self.remote_started = Some(Instant::now());
                self.set_now(rid);
                self.remote_send_next();
                self.after_queue_change();
            }
        }

        if let Some(v) = s.volume {
            let recently_touched = self.volume_touched.is_some_and(|t| t.elapsed() < Duration::from_millis(OWN_VOLUME_CHANGE_MS));
            if !recently_touched && (v - self.settings.volume).abs() > VOLUME_CHANGE_EPSILON {
                self.settings.volume = v;
                self.ui.set_volume(v);
                let key = self.output_key();
                self.settings.output_volumes.insert(key, v);
            }
        }

        let was_playing = self.remote_state.state == TransportState::Playing;
        let started_long_ago = self.remote_started.map(|t| t.elapsed() > Duration::from_secs(4)).unwrap_or(false);
        // Only treat a stop as the end of the track if it was nearly over: a
        // player can stop briefly while it re-buffers after a seek.
        let est = self.remote_clock.estimate(Instant::now()).unwrap_or(self.remote_state.position_ms);
        let dur = if self.remote_state.duration_ms > 0 {
            self.remote_state.duration_ms
        } else {
            self.now.as_ref().map(|t| t.duration_ms).unwrap_or(0)
        };
        let near_end = dur == 0 || est + NEAR_END_MS >= dur;
        let recently_sought = self.remote_sought.is_some_and(|t| t.elapsed() < Duration::from_secs(SEEK_SETTLE_SECS));
        let ended = was_playing && s.state == TransportState::Stopped && started_long_ago && near_end && !recently_sought;
        self.remote_clock.report(s.position_ms, s.state == TransportState::Playing, Instant::now());
        let vol = self.remote_state.volume;
        self.remote_state = RemoteStatus { volume: s.volume.or(vol), ..s };
        if ended {
            if let Some(t) = self.now.clone() {
                crate::util::log_failure("record play", self.lib.record_play(t.id));
                self.after_stats_change(t.id);
            }
            self.next(false);
        }
    }

    /// Tell the player what follows the current track, for gapless playback.
    pub(super) fn remote_send_next(&mut self) {
        if let (Some(tx), Some(n)) = (&self.remote_tx, self.queue.peek_next().and_then(|id| self.lib.get(id))) {
            crate::util::send_or_drop(tx, RemoteCmd::SetNext(n));
        }
    }

    /// Any command that changes what the player is doing: older status replies no longer apply.
    pub(super) fn remote_bump(&mut self) {
        self.remote_gen = self.remote_gen.wrapping_add(1);
        self.poll_in_flight = false;
    }

    /// Identifies the output in use, for remembering its volume.
    pub(super) fn output_key(&self) -> String {
        match &self.remote_name {
            Some(n) => format!("net:{}", n.split(" + ").next().unwrap_or(n)),
            None => format!("local:{}:{}", self.settings.output.route, self.settings.output.device),
        }
    }

    /// Put the slider back where it was last left for this output. Network
    /// players report their own volume, which takes over once it arrives.
    pub(super) fn restore_output_volume(&mut self) {
        let key = self.output_key();
        let v = match self.settings.output_volumes.get(&key) {
            Some(v) => *v,
            None if self.remote_tx.is_some() => self.settings.volume.min(FIRST_NETWORK_VOLUME_MAX),
            None => self.settings.local_volume,
        };
        self.settings.volume = v;
        self.ui.set_volume(v);
        if self.remote_tx.is_some() {
            self.last_volume_poll = Instant::now() - Duration::from_secs(10);
            self.volume_touched = None;
        } else {
            self.settings.local_volume = v;
            self.update_volume_enabled();
        }
    }

    /// Level the visual mirror applies, so the meters read as they would on
    /// the local output at its volume (and with ReplayGain).
    pub(super) fn mirror_gain(&self, t: &Track) -> f32 {
        let rg = replaygain::playback_gain(t, &self.settings.replaygain, self.album_context(t));
        let lv = self.settings.local_volume;
        let vol = if self.settings.output.bit_perfect { 1.0 } else { lv * lv * lv };
        rg * vol
    }
}
