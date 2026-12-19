// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! The play queue: an ordered list of tracks with a "now playing" position.
//!
//! Tracks before the position are history (shown dimmed), tracks after it
//! are up next. Everything that plays goes through the queue.
//!
//! * Shuffle reorders the *upcoming* tracks visibly and remembers their
//!   original order so turning shuffle off restores it.
//! * Repeat one / all apply when the end of a track / the queue is reached.
//! * Each entry has a unique key, so the same track can appear twice.

use crate::model::{RepeatMode, TrackId};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub key: u64,
    pub id: TrackId,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayQueue {
    pub items: Vec<Entry>,
    /// Index of the playing (or last played) entry.
    pub current: Option<usize>,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    /// Upcoming keys in their order before shuffling.
    #[serde(default)]
    unshuffled: Vec<u64>,
    next_key: u64,
}

impl PlayQueue {
    fn entries(&mut self, ids: &[TrackId]) -> Vec<Entry> {
        ids.iter()
            .map(|&id| {
                self.next_key += 1;
                Entry { key: self.next_key, id }
            })
            .collect()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn ids(&self) -> Vec<TrackId> {
        self.items.iter().map(|e| e.id).collect()
    }

    pub fn current_id(&self) -> Option<TrackId> {
        self.current.and_then(|i| self.items.get(i)).map(|e| e.id)
    }

    /// First index of the upcoming part.
    fn upcoming_start(&self) -> usize {
        self.current.map(|c| c + 1).unwrap_or(0)
    }

    /// Replace everything and point at `start` (not yet "played").
    pub fn replace(&mut self, ids: &[TrackId], start: usize) -> Option<TrackId> {
        self.items = self.entries(ids);
        self.unshuffled.clear();
        if self.items.is_empty() {
            self.current = None;
            return None;
        }
        let start = start.min(self.items.len() - 1);
        self.current = Some(start);
        if self.shuffle {
            self.shuffle_upcoming();
        }
        self.current_id()
    }

    /// Insert at `index` (clamped). Returns the index of the first inserted entry.
    pub fn insert(&mut self, index: usize, ids: &[TrackId]) -> usize {
        let index = index.min(self.items.len());
        let new = self.entries(ids);
        let n = new.len();
        if index >= self.upcoming_start() {
            self.unshuffled.extend(new.iter().map(|e| e.key));
        }
        self.items.splice(index..index, new);
        if let Some(c) = self.current {
            if index <= c && !self.items.is_empty() {
                self.current = Some(c + n);
            }
        }
        index
    }

    /// Add tracks at the end; returns the position of the first.
    pub fn append(&mut self, ids: &[TrackId]) -> usize {
        self.insert(self.items.len(), ids)
    }

    /// Insert right after the current track.
    pub fn play_next(&mut self, ids: &[TrackId]) -> usize {
        self.insert(self.upcoming_start(), ids)
    }

    /// Remove entries by index. The playing entry is kept.
    pub fn remove(&mut self, indices: &[usize]) {
        let mut idx: Vec<usize> = indices.iter().copied().filter(|&i| i < self.items.len() && Some(i) != self.current).collect();
        idx.sort_unstable();
        idx.dedup();
        for &i in idx.iter().rev() {
            let e = self.items.remove(i);
            self.unshuffled.retain(|&k| k != e.key);
            if let Some(c) = self.current {
                if i < c {
                    self.current = Some(c - 1);
                }
            }
        }
    }

    /// Remove everything except the playing track.
    pub fn clear(&mut self) {
        match self.current_entry() {
            Some(e) => {
                self.items = vec![e];
                self.current = Some(0);
            }
            None => {
                self.items.clear();
                self.current = None;
            }
        }
        self.unshuffled.clear();
    }

    /// Empty the queue completely.
    pub fn reset(&mut self) {
        self.items.clear();
        self.current = None;
        self.unshuffled.clear();
    }

    /// Remove everything after the playing track.
    pub fn clear_upcoming(&mut self) {
        let s = self.upcoming_start();
        self.items.truncate(s);
        self.unshuffled.clear();
    }

    fn current_entry(&self) -> Option<Entry> {
        self.current.and_then(|i| self.items.get(i).copied())
    }

    /// Move entries (by index) so they start at `to` (an index in the list
    /// before the move). Keeps their relative order and the playing entry.
    pub fn move_to(&mut self, from: &[usize], to: usize) {
        let mut from: Vec<usize> = from.iter().copied().filter(|&i| i < self.items.len()).collect();
        from.sort_unstable();
        from.dedup();
        if from.is_empty() {
            return;
        }
        let cur = self.current_entry();
        let moving: Vec<Entry> = from.iter().map(|&i| self.items[i]).collect();
        let before = from.iter().filter(|&&i| i < to).count();
        for &i in from.iter().rev() {
            self.items.remove(i);
        }
        let at = to.saturating_sub(before).min(self.items.len());
        self.items.splice(at..at, moving);
        if let Some(c) = cur {
            self.current = self.items.iter().position(|e| e.key == c.key);
        }
    }

    /// Jump to an entry and return its track.
    pub fn jump(&mut self, index: usize) -> Option<TrackId> {
        if index < self.items.len() {
            self.current = Some(index);
            self.current_id()
        } else {
            None
        }
    }

    fn next_index(&self, user: bool) -> Option<usize> {
        if self.items.is_empty() {
            return None;
        }
        if self.repeat == RepeatMode::One && !user {
            if let Some(c) = self.current {
                return Some(c);
            }
        }
        let n = self.upcoming_start();
        if n < self.items.len() {
            Some(n)
        } else if self.repeat == RepeatMode::All {
            Some(0)
        } else {
            None
        }
    }

    /// The track that will play next, without moving (for gapless preloading).
    pub fn peek_next(&self) -> Option<TrackId> {
        self.next_index(false).map(|i| self.items[i].id)
    }

    /// Advance to the next entry. `user` is true for an explicit "next".
    pub fn advance(&mut self, user: bool) -> Option<TrackId> {
        let i = self.next_index(user)?;
        let wrapped = Some(i) <= self.current && self.current != Some(i);
        self.current = Some(i);
        if wrapped && self.shuffle {
            // Reshuffle the rest of the queue for the next lap.
            self.unshuffled = self.items[i + 1..].iter().map(|e| e.key).collect();
            let mut rest = self.items.split_off(i + 1);
            rest.shuffle(&mut rand::thread_rng());
            self.items.extend(rest);
        }
        self.current_id()
    }

    /// Step back one track.
    pub fn previous(&mut self) -> Option<TrackId> {
        let c = self.current?;
        let i = if c == 0 {
            if self.repeat == RepeatMode::All {
                self.items.len().checked_sub(1)?
            } else {
                0
            }
        } else {
            c - 1
        };
        self.current = Some(i);
        self.current_id()
    }

    fn shuffle_upcoming(&mut self) {
        let s = self.upcoming_start();
        self.unshuffled = self.items[s..].iter().map(|e| e.key).collect();
        let mut rest = self.items.split_off(s);
        rest.shuffle(&mut rand::thread_rng());
        self.items.extend(rest);
    }

    /// Turn shuffle on (the upcoming tracks are put in a random order) or off
    /// (their original order comes back, with anything added since at the end).
    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if on {
            self.shuffle_upcoming();
        } else {
            // Restore the remembered order; entries added since go at the end.
            let s = self.upcoming_start();
            let mut rest = self.items.split_off(s);
            let pos = |k: u64| self.unshuffled.iter().position(|&u| u == k).unwrap_or(usize::MAX);
            rest.sort_by_key(|e| pos(e.key));
            self.items.extend(rest);
            self.unshuffled.clear();
        }
    }

    /// Point at a track the engine reports as playing (gapless transitions).
    pub fn sync_to(&mut self, id: TrackId) {
        if self.current_id() == Some(id) {
            return;
        }
        if self.peek_next() == Some(id) {
            self.advance(false);
            return;
        }
        let s = self.upcoming_start();
        if let Some(p) = self.items[s.min(self.items.len())..].iter().position(|e| e.id == id) {
            self.current = Some(s + p);
        } else if let Some(p) = self.items.iter().position(|e| e.id == id) {
            self.current = Some(p);
        }
    }

    /// Save the queue so it survives a restart. Failure is logged: losing
    /// the queue is a nuisance, not worth interrupting playback for.
    pub fn save(&self, path: &std::path::Path) {
        let written = serde_json::to_string(self).map_err(anyhow::Error::from).and_then(|s| Ok(std::fs::write(path, s)?));
        if let Err(e) = written {
            log::warn!("saving the queue to {}: {e:#}", path.display());
        }
    }

    /// Load the queue saved last time, or start empty (first run, or a file
    /// that can't be parsed, which is logged).
    pub fn load(path: &std::path::Path) -> PlayQueue {
        let Some(text) = crate::util::read_optional(path) else { return PlayQueue::default() };
        serde_json::from_str(&text).unwrap_or_else(|e| {
            log::warn!("{}: {e}", path.display());
            PlayQueue::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(ids: &[i64]) -> PlayQueue {
        let mut q = PlayQueue::default();
        q.replace(ids, 0);
        q
    }

    #[test]
    fn plays_through_and_stops() {
        let mut q = q(&[1, 2, 3]);
        assert_eq!(q.current_id(), Some(1));
        assert_eq!(q.advance(false), Some(2));
        assert_eq!(q.advance(false), Some(3));
        assert_eq!(q.advance(false), None);
        assert_eq!(q.current_id(), Some(3));
    }

    #[test]
    fn append_insert_play_next_keep_current() {
        let mut q = q(&[1, 2, 3]);
        q.advance(false); // playing 2
        q.play_next(&[9]);
        assert_eq!(q.ids(), vec![1, 2, 9, 3]);
        q.insert(0, &[7, 8]);
        assert_eq!(q.ids(), vec![7, 8, 1, 2, 9, 3]);
        assert_eq!(q.current_id(), Some(2));
        assert_eq!(q.peek_next(), Some(9));
        q.append(&[5]);
        assert_eq!(*q.ids().last().unwrap(), 5);
    }

    #[test]
    fn remove_and_move_preserve_playing_entry() {
        let mut q = q(&[1, 2, 3, 4, 5]);
        q.jump(2); // playing 3
        q.remove(&[0, 2, 4]); // 3 is playing: kept
        assert_eq!(q.ids(), vec![2, 3, 4]);
        assert_eq!(q.current_id(), Some(3));
        // Drag "2" to after "4" (drop index 3 = end).
        q.move_to(&[0], 3);
        assert_eq!(q.ids(), vec![3, 4, 2]);
        assert_eq!(q.current_id(), Some(3));
        // Drag "4","2" to the top.
        q.move_to(&[1, 2], 0);
        assert_eq!(q.ids(), vec![4, 2, 3]);
        assert_eq!(q.current_id(), Some(3));
    }

    #[test]
    fn duplicates_are_allowed() {
        let mut q = q(&[1, 1, 2]);
        assert_eq!(q.advance(false), Some(1));
        assert_eq!(q.current, Some(1));
        q.remove(&[0]);
        assert_eq!(q.ids(), vec![1, 2]);
    }

    #[test]
    fn repeat_modes() {
        let mut q = q(&[1, 2]);
        q.repeat = RepeatMode::All;
        q.advance(false);
        assert_eq!(q.advance(false), Some(1));
        q.repeat = RepeatMode::One;
        assert_eq!(q.advance(false), Some(1));
        assert_eq!(q.advance(true), Some(2));
    }

    #[test]
    fn shuffle_only_touches_upcoming_and_restores() {
        let ids: Vec<i64> = (1..=40).collect();
        let mut q = q(&ids);
        q.jump(4);
        q.set_shuffle(true);
        assert_eq!(&q.ids()[..5], &[1, 2, 3, 4, 5]);
        assert_ne!(q.ids(), ids);
        q.set_shuffle(false);
        assert_eq!(q.ids(), ids);
    }

    #[test]
    fn sync_handles_gapless_and_edits() {
        let mut q = q(&[1, 2, 3, 4]);
        q.sync_to(2);
        assert_eq!(q.current, Some(1));
        q.sync_to(4);
        assert_eq!(q.current, Some(3));
    }

    #[test]
    fn save_and_load() {
        let mut q = q(&[3, 4]);
        q.advance(false);
        let p = std::env::temp_dir().join(format!("orpheus-q-{}.json", std::process::id()));
        q.save(&p);
        let l = PlayQueue::load(&p);
        assert_eq!(l.ids(), vec![3, 4]);
        assert_eq!(l.current_id(), Some(4));
    }
}
