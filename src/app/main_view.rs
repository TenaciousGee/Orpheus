// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Centre panel: the play queue (tab 0) and open playlists (further tabs),
//! plus everything that starts or changes playback.

use super::*;

impl App {
    // ------------------------------------------------------------------
    // Tabs

    fn current_playlist(&self) -> Option<i64> {
        if self.main_tab == 0 {
            None
        } else {
            self.main_tabs.get(self.main_tab - 1).copied()
        }
    }

    fn current_is_static(&self) -> bool {
        self.current_playlist().and_then(|id| self.lib.playlist(id)).map(|p| p.kind == PlaylistKind::Static).unwrap_or(false)
    }

    pub(super) fn push_main_tabs(&mut self) {
        // Drop tabs whose playlist no longer exists.
        let ids: Vec<i64> = self.main_tabs.iter().copied().filter(|&id| self.lib.playlist(id).is_some()).collect();
        if ids.len() != self.main_tabs.len() {
            self.main_tabs = ids;
            self.main_tab = self.main_tab.min(self.main_tabs.len());
        }
        let mut names = vec![ss(format!("Play queue ({})", self.queue.len()))];
        names.extend(self.main_tabs.iter().map(|&id| ss(self.lib.playlist(id).map(|p| p.name).unwrap_or_default())));
        self.ui.set_main_tabs(ModelRc::from(Rc::new(VecModel::from(names))));
        self.ui.set_main_tab(self.main_tab as i32);
    }

    pub(super) fn select_main_tab(&mut self, i: usize) {
        self.main_tab = i.min(self.main_tabs.len());
        self.ui.set_main_tab(self.main_tab as i32);
        self.view_sort.clear();
        self.selection.clear();
        self.anchor = None;
        self.refresh_main();
    }

    pub(super) fn close_main_tab(&mut self, i: usize) {
        if i == 0 || i > self.main_tabs.len() {
            return;
        }
        self.main_tabs.remove(i - 1);
        if self.main_tab >= i {
            self.main_tab -= 1;
        }
        self.select_main_tab(self.main_tab);
    }

    pub(super) fn open_playlist_tab(&mut self, id: i64) {
        let pos = match self.main_tabs.iter().position(|&p| p == id) {
            Some(p) => p,
            None => {
                self.main_tabs.push(id);
                self.main_tabs.len() - 1
            }
        };
        self.select_main_tab(pos + 1);
    }

    // ------------------------------------------------------------------
    // Rows

    pub(super) fn refresh_main(&mut self) {
        self.rows = match self.current_playlist() {
            None => self.lib.get_many(&self.queue.ids()),
            Some(id) => {
                let mut v = self.lib.playlist_tracks(id).unwrap_or_default();
                if !self.view_sort.is_empty() {
                    sort_tracks(&mut v, &self.view_sort.clone());
                }
                v
            }
        };
        self.selection.retain(|&i| i < self.rows.len());
        let rows: Vec<TrackRow> = (0..self.rows.len()).map(|i| self.row(i)).collect();
        self.row_model.set_vec(rows);
        self.push_main_header();
        self.push_main_tabs();
    }

    fn push_main_header(&mut self) {
        let total: u64 = self.rows.iter().map(|t| t.duration_ms).sum();
        let is_queue = self.main_tab == 0;
        self.ui.set_is_queue(is_queue);
        if is_queue {
            let remaining: u64 = match self.queue.current {
                Some(c) => self.rows.iter().skip(c + 1).map(|t| t.duration_ms).sum(),
                None => total,
            };
            let left = self.queue.current.map(|c| self.rows.len().saturating_sub(c + 1)).unwrap_or(self.rows.len());
            let mode = if self.mode == PlaybackMode::PlaylistLed { "Playlist-led" } else { "Queue-led" };
            self.ui.set_view_title(ss("Play queue"));
            self.ui.set_view_missing(self.rows.iter().filter(|t| t.missing).count() as i32);
            self.ui.set_view_subtitle(ss(format!(
                "{} tracks \u{00B7} {} \u{00B7} {left} to go ({}) \u{00B7} {mode}",
                self.rows.len(),
                fmt_time(total),
                fmt_time(remaining)
            )));
            self.ui.set_view_editable(true);
        } else {
            let p = self.current_playlist().and_then(|id| self.lib.playlist(id));
            let (name, kind) = match &p {
                Some(p) => (
                    p.name.clone(),
                    match &p.kind {
                        PlaylistKind::Auto { query, .. } => format!("Auto-playlist \u{00B7} {query}"),
                        PlaylistKind::Static => "Playlist".to_string(),
                    },
                ),
                None => (String::new(), String::new()),
            };
            self.ui.set_view_title(ss(name));
            let is_static = matches!(p.as_ref().map(|p| &p.kind), Some(PlaylistKind::Static));
            self.ui.set_view_missing(if is_static { self.rows.iter().filter(|t| t.missing).count() as i32 } else { 0 });
            self.ui.set_view_subtitle(ss(format!("{kind} \u{00B7} {} tracks \u{00B7} {}", self.rows.len(), fmt_time(total))));
            self.ui.set_view_editable(self.current_is_static());
        }
        self.ui.set_sort_key(ss(&self.view_sort));
    }

    pub(super) fn row(&self, i: usize) -> TrackRow {
        let t = &self.rows[i];
        let is_queue = self.main_tab == 0;
        let (playing, played) = if is_queue {
            let cur = self.queue.current;
            let audible = self.now.as_ref().map(|n| n.id) == Some(t.id);
            (cur == Some(i) && audible, cur.map(|c| i < c).unwrap_or(false))
        } else {
            (self.now.as_ref().map(|n| n.id) == Some(t.id), false)
        };
        TrackRow {
            id: t.id as i32,
            num: ss(if is_queue {
                format!("{}", i + 1)
            } else {
                match (t.disc_no, t.track_no) {
                    (Some(d), Some(n)) if d > 1 => format!("{d}.{n:02}"),
                    (_, Some(n)) if self.view_sort == "track" => format!("{n:02}"),
                    _ => format!("{}", i + 1),
                }
            }),
            title: ss(t.display_title()),
            artist: ss(t.display_artist()),
            album: ss(&t.album),
            year: ss(t.year.map(|y| y.to_string()).unwrap_or_default()),
            duration: ss(fmt_time(t.duration_ms)),
            rating: t.rating as i32,
            loved: t.loved,
            plays: t.play_count as i32,
            format: ss(t.format_badge()),
            playing,
            played,
            selected: self.selection.contains(&i),
            cue: t.cue_index.is_some(),
            missing: t.missing,
            badge: ss(if self.settings.badges_queue { crate::library::sources::badge(&t.root).unwrap_or_default() } else { String::new() }),
        }
    }

    /// Update the playing/played flags without rebuilding the list.
    pub(super) fn refresh_main_flags(&mut self) {
        for i in 0..self.row_model.row_count().min(self.rows.len()) {
            let r = self.row(i);
            let old = self.row_model.row_data(i).unwrap();
            if old.playing != r.playing || old.played != r.played || old.num != r.num {
                self.row_model.set_row_data(i, r);
            }
        }
        if self.main_tab == 0 {
            self.push_main_header();
        }
    }

    pub(super) fn update_row(&mut self, i: usize) {
        if i < self.rows.len() {
            let r = self.row(i);
            self.row_model.set_row_data(i, r);
        }
    }

    pub(super) fn select(&mut self, i: usize, ctrl: bool, shift: bool) {
        let before: Vec<usize> = self.selection.iter().copied().collect();
        if shift {
            let a = self.anchor.unwrap_or(i);
            if !ctrl {
                self.selection.clear();
            }
            for k in a.min(i)..=a.max(i) {
                self.selection.insert(k);
            }
        } else if ctrl {
            if !self.selection.remove(&i) {
                self.selection.insert(i);
            }
            self.anchor = Some(i);
        } else {
            self.selection.clear();
            self.selection.insert(i);
            self.anchor = Some(i);
        }
        let mut touched: HashSet<usize> = before.into_iter().collect();
        touched.extend(self.selection.iter().copied());
        for k in touched {
            self.update_row(k);
        }
    }

    fn selected_indices(&self, i: usize) -> Vec<usize> {
        let mut v: Vec<usize> = if self.selection.contains(&i) { self.selection.iter().copied().collect() } else { vec![i] };
        v.sort_unstable();
        v.retain(|&k| k < self.rows.len());
        v
    }

    /// Ids for an action on row `i`: the selection if `i` is part of it, else just `i`.
    pub(super) fn selected_ids(&self, i: usize) -> Vec<TrackId> {
        self.selected_indices(i).into_iter().map(|k| self.rows[k].id).collect()
    }

    pub(super) fn sort_view(&mut self, key: &str) {
        if self.main_tab == 0 {
            return; // the queue is ordered by hand
        }
        self.view_sort = key.to_string();
        // Sorting a static playlist reorders it for good, like dragging would.
        if self.current_is_static() {
            if let Some(id) = self.current_playlist() {
                let mut v = self.lib.playlist_tracks(id).unwrap_or_default();
                sort_tracks(&mut v, key);
                let ids: Vec<TrackId> = v.iter().map(|t| t.id).collect();
                let _ = self.lib.set_playlist_tracks(id, &ids);
                self.view_sort.clear();
                self.ui.set_sort_key(ss(key));
            }
        }
        self.selection.clear();
        self.refresh_main();
        self.ui.set_sort_key(ss(key));
    }

    pub(super) fn rate_rows(&mut self, i: usize, r: u8) {
        for id in self.selected_ids(i) {
            let _ = self.lib.set_rating(id, r);
            self.after_stats_change(id);
        }
    }

    pub(super) fn love_row(&mut self, i: usize) {
        if let Some(t) = self.rows.get(i).cloned() {
            let _ = self.lib.set_loved(t.id, !t.loved);
            self.after_stats_change(t.id);
        }
    }

    pub(super) fn after_stats_change(&mut self, id: TrackId) {
        if let Some(t) = self.lib.get(id) {
            for i in 0..self.rows.len() {
                if self.rows[i].id == id {
                    self.rows[i] = t.clone();
                    self.update_row(i);
                }
            }
            if self.now.as_ref().map(|n| n.id) == Some(id) {
                self.ui.set_now_rating(t.rating as i32);
                self.ui.set_now_loved(t.loved);
                self.ui.set_now_plays(t.play_count as i32);
                self.now = Some(t);
            }
        }
    }

    // ------------------------------------------------------------------
    // Editing

    /// Insert tracks at a row position in the current view (queue or static playlist).
    pub(super) fn insert_into_view(&mut self, at: usize, ids: &[TrackId]) {
        if ids.is_empty() {
            return;
        }
        match self.current_playlist() {
            None => {
                let was_idle = self.queue.is_empty() || self.now.is_none();
                let first = self.queue.insert(at, ids);
                if was_idle && !self.is_playing() {
                    self.queue.jump(first);
                    self.play_current();
                }
                self.after_queue_change();
                self.toast(&format!("Added {} track(s) to the queue", ids.len()));
            }
            Some(pid) if self.current_is_static() => {
                let mut cur = self.lib.playlist_track_ids(pid).unwrap_or_default();
                let at = at.min(cur.len());
                cur.splice(at..at, ids.iter().copied());
                let _ = self.lib.set_playlist_tracks(pid, &cur);
                self.refresh_main();
                self.refresh_playlist_tree();
                self.toast(&format!("Added {} track(s) to the playlist", ids.len()));
            }
            Some(_) => self.toast("Auto-playlists are defined by their query; edit the query instead"),
        }
    }

    /// Move rows (drag within the list).
    pub(super) fn move_rows(&mut self, sel: &[usize], to: usize) {
        match self.current_playlist() {
            None => {
                self.queue.move_to(sel, to);
                let n = sel.len();
                let start = to.saturating_sub(sel.iter().filter(|&&i| i < to).count());
                self.selection = (start..start + n).collect();
                self.after_queue_change();
            }
            Some(pid) if self.current_is_static() => {
                let mut ids = self.lib.playlist_track_ids(pid).unwrap_or_default();
                let moving: Vec<TrackId> = sel.iter().filter_map(|&i| ids.get(i).copied()).collect();
                let before = sel.iter().filter(|&&i| i < to).count();
                for &i in sel.iter().rev() {
                    if i < ids.len() {
                        ids.remove(i);
                    }
                }
                let at = to.saturating_sub(before).min(ids.len());
                ids.splice(at..at, moving.iter().copied());
                let _ = self.lib.set_playlist_tracks(pid, &ids);
                self.selection = (at..at + moving.len()).collect();
                self.refresh_main();
                self.refresh_playlist_tree();
            }
            Some(_) => {}
        }
    }

    pub(super) fn row_activate(&mut self, i: usize) {
        match self.current_playlist() {
            None => {
                self.queue.jump(i);
                self.play_current();
                self.after_queue_change();
            }
            Some(_) => {
                let ids: Vec<TrackId> = self.rows.iter().map(|t| t.id).collect();
                if self.mode == PlaybackMode::PlaylistLed {
                    self.play_collection(&ids, i);
                } else {
                    self.play_collection(&ids[i..=i], 0);
                }
            }
        }
    }

    pub(super) fn row_action(&mut self, act: &str, i: usize) {
        let ids = self.selected_ids(i);
        match act {
            "play" => self.row_activate(i),
            "play-next" => {
                if self.main_tab == 0 {
                    // Move the selection to play next.
                    let sel = self.selected_indices(i);
                    let to = self.queue.current.map(|c| c + 1).unwrap_or(0);
                    self.move_rows(&sel, to);
                } else {
                    self.queue.play_next(&ids);
                    self.after_queue_change();
                }
                self.toast(&format!("{} track(s) will play next", ids.len()));
            }
            "queue" => self.add_to_queue(&ids),
            "new-playlist" => {
                self.pending_new_playlist = ids;
                self.prompt("new-playlist", "New playlist from selection", "");
            }
            "remove" => {
                let sel = self.selected_indices(i);
                match self.current_playlist() {
                    None => {
                        let n = sel.iter().filter(|&&k| Some(k) != self.queue.current).count();
                        self.queue.remove(&sel);
                        self.selection.clear();
                        self.after_queue_change();
                        if n < sel.len() {
                            self.toast("The playing track stays in the queue");
                        }
                    }
                    Some(pid) if self.current_is_static() => {
                        let keep: Vec<TrackId> =
                            self.rows.iter().enumerate().filter(|(k, _)| !sel.contains(k)).map(|(_, t)| t.id).collect();
                        let _ = self.lib.set_playlist_tracks(pid, &keep);
                        self.selection.clear();
                        self.refresh_main();
                        self.refresh_playlist_tree();
                    }
                    Some(_) => {}
                }
            }
            "rg-track" => self.calc_replaygain(ids, false),
            "rg-album" => self.calc_replaygain(ids, true),
            "tags" => self.open_tag_editor(&ids),
            "art" => {
                if let Some(t) = self.rows.get(i).cloned() {
                    self.fetch_art(t, true);
                    self.toast("Looking for artwork\u{2026}");
                }
            }
            _ => {}
        }
    }

    pub(super) fn view_action(&mut self, act: &str) {
        let ids: Vec<TrackId> = self.rows.iter().map(|t| t.id).collect();
        match act {
            "clear-upcoming" => {
                self.queue.clear_upcoming();
                self.after_queue_change();
            }
            "clear-all" => {
                // Keep a track that is actually playing; a paused or stopped one goes too.
                let paused = if self.remote_tx.is_some() {
                    self.remote_state.state == "PAUSED_PLAYBACK"
                } else {
                    self.engine.shared.paused.load(Ordering::Relaxed)
                };
                self.queue.clear();
                if !self.is_playing() || paused {
                    if self.is_playing() {
                        self.stop();
                    }
                    self.queue.reset();
                    self.clear_now();
                }
                self.selection.clear();
                self.after_queue_change();
            }
            "play" => self.play_collection(&ids, 0),
            "queue" => self.add_to_queue(&ids),
            "save-as-playlist" => {
                self.pending_new_playlist = ids;
                let name = if self.main_tab == 0 { "Queue".to_string() } else { format!("{} (copy)", self.ui.get_view_title()) };
                self.prompt("new-playlist", "Save as playlist", &name);
            }
            "rebuild" => {
                let pid = self.current_playlist();
                if pid.is_some() || self.main_tab == 0 {
                    self.rebuild_from_library(pid);
                }
            }
            "export" => {
                let name = if self.main_tab == 0 { "Play queue".to_string() } else { self.ui.get_view_title().to_string() };
                self.export_ids(&ids, &name);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------
    // Playback through the queue

    /// Nothing loaded: blank the now-playing details.
    pub(super) fn clear_now(&mut self) {
        self.now = None;
        self.wave = None;
        self.mirror = None;
        let ui = &self.ui;
        ui.set_has_track(false);
        ui.set_has_art(false);
        ui.set_has_waveform(false);
        ui.set_now_title(ss(""));
        ui.set_now_artist(ss(""));
        ui.set_now_album(ss(""));
        ui.set_now_format(ss(""));
        ui.set_now_output(ss(""));
        ui.set_now_loved(false);
        ui.set_now_rating(0);
        ui.set_now_plays(0);
        ui.set_bit_perfect(false);
        ui.set_resampling(false);
        ui.set_progress(0.0);
        ui.set_position_text(ss("0:00"));
        ui.set_duration_text(ss("0:00"));
        self.lyrics = Default::default();
        self.last_lyric = None;
        self.push_lyrics();
    }

    pub(super) fn is_playing(&self) -> bool {
        if self.remote_tx.is_some() {
            matches!(self.remote_state.state.as_str(), "PLAYING" | "TRANSITIONING" | "PAUSED_PLAYBACK")
        } else {
            self.engine.shared.playing.load(Ordering::Relaxed)
        }
    }

    /// Play a collection according to the playback mode: playlist-led replaces
    /// the queue; queue-led slots it in after the current track and starts it.
    pub(super) fn play_collection(&mut self, ids: &[TrackId], start: usize) {
        if ids.is_empty() {
            return;
        }
        match self.mode {
            PlaybackMode::PlaylistLed => {
                self.queue.replace(ids, start);
            }
            PlaybackMode::QueueLed => {
                let at = if self.queue.current.is_some() && self.is_playing() { self.queue.current.unwrap() + 1 } else { self.queue.len() };
                let first = self.queue.insert(at, ids);
                self.queue.jump(first + start.min(ids.len() - 1));
            }
        }
        self.play_current();
        self.after_queue_change();
    }

    pub(super) fn add_to_queue(&mut self, ids: &[TrackId]) {
        if ids.is_empty() {
            return;
        }
        let idle = !self.is_playing();
        let first = self.queue.append(ids);
        if idle {
            self.queue.jump(first);
            self.play_current();
        }
        self.after_queue_change();
        self.toast(&format!("Queued {} track(s)", ids.len()));
    }

    pub(super) fn play_current(&mut self) {
        if let Some(id) = self.queue.current_id() {
            self.play_id(id);
        }
    }

    pub(super) fn play_id(&mut self, id: TrackId) {
        let Some(t) = self.lib.get(id) else { return };
        // (Network files are checked when they're opened, off this thread.)
        if !crate::vfs::is_remote(&t.path) && !t.path.exists() {
            self.lib.mark_missing(id);
            self.status(&format!("\u{201C}{}\u{201D} can't be found; it may have been moved or deleted", t.display_title()));
            self.refresh_main();
            self.refresh_playlist_tree();
            return;
        }
        if let Some(tx) = &self.remote_tx {
            let next = self.queue.peek_next().and_then(|n| self.lib.get(n));
            let _ = tx.send(RemoteCmd::Play(t.clone(), next));
            self.remote_bump();
            self.remote_clock.reset();
            self.remote_started = Some(Instant::now());
            self.remote_state = RemoteStatus {
                state: "TRANSITIONING".into(),
                duration_ms: t.duration_ms,
                volume: self.remote_state.volume,
                ..Default::default()
            };
            self.info = OutputInfo { device: self.remote_name.clone().unwrap_or_default(), ..Default::default() };
            self.set_now(id);
        } else {
            self.pending_play = Some((id, Instant::now()));
            self.engine.send(Cmd::Play(self.play_item(&t)));
        }
    }

    /// Album gain applies when neighbouring queue entries are from the same album.
    pub(super) fn album_context(&self, t: &Track) -> bool {
        if t.album.is_empty() {
            return false;
        }
        let Some(c) = self.queue.current else { return false };
        let ids = self.queue.ids();
        let same =
            |i: Option<usize>| i.and_then(|i| ids.get(i)).and_then(|id| self.lib.get(*id)).map(|n| n.album == t.album).unwrap_or(false);
        same(c.checked_sub(1)) || same(Some(c + 1))
    }

    pub(super) fn queue_next_to_engine(&mut self) {
        if self.remote_tx.is_some() {
            return;
        }
        let next = self.queue.peek_next().and_then(|id| self.lib.get(id)).map(|t| self.play_item(&t));
        self.engine.send(Cmd::SetNext(next));
    }

    pub(super) fn play_pause(&mut self) {
        if let Some(tx) = &self.remote_tx {
            if self.now.is_none() || self.remote_state.state == "STOPPED" {
                self.play_current_or_first();
            } else if self.remote_state.state == "PLAYING" {
                let _ = tx.send(RemoteCmd::Pause);
                self.remote_state.state = "PAUSED_PLAYBACK".into();
                self.remote_bump();
            } else {
                let _ = tx.send(RemoteCmd::Resume);
                self.remote_state.state = "PLAYING".into();
                self.remote_bump();
            }
            return;
        }
        if self.engine.shared.playing.load(Ordering::Relaxed) {
            self.engine.send(Cmd::TogglePause);
        } else {
            self.play_current_or_first();
        }
    }

    fn play_current_or_first(&mut self) {
        if self.queue.current.is_none() && !self.queue.is_empty() {
            self.queue.jump(0);
        }
        if self.queue.current.is_some() {
            self.play_current();
            self.after_queue_change();
        } else {
            self.toast("The queue is empty: double-click or drag something from the library");
        }
    }

    pub(super) fn after_queue_change(&mut self) {
        self.queue.save(&queue_path());
        self.push_transport_flags();
        if self.main_tab == 0 {
            self.refresh_main();
        } else {
            self.push_main_tabs();
        }
        self.queue_next_to_engine();
    }

    pub(super) fn push_transport_flags(&mut self) {
        self.ui.set_shuffle(self.queue.shuffle);
        self.ui.set_repeat(match self.queue.repeat {
            RepeatMode::Off => 0,
            RepeatMode::All => 1,
            RepeatMode::One => 2,
        });
        self.ui.set_queue_led(self.mode == PlaybackMode::QueueLed);
    }
}

impl App {
    /// Find moved songs again: for each missing track, look in the library for
    /// the same song at its new location. Works on a static playlist, or the
    /// queue when `pid` is None. Returns (found, still missing).
    pub(super) fn rebuild_from_library(&mut self, pid: Option<i64>) -> (usize, usize) {
        let ids: Vec<TrackId> = match pid {
            Some(p) => self.lib.playlist_track_ids(p).unwrap_or_default(),
            None => self.queue.items.iter().map(|e| e.id).collect(),
        };
        let tracks = self.lib.get_many(&ids);
        let mut map: HashMap<TrackId, TrackId> = HashMap::new();
        let mut still = 0;
        for t in tracks.iter().filter(|t| t.missing || (!crate::vfs::is_remote(&t.path) && !t.path.exists())) {
            if map.contains_key(&t.id) {
                continue;
            }
            match self.lib.find_moved(t) {
                Some(n) => {
                    self.lib.carry_stats(t.id, n);
                    map.insert(t.id, n);
                }
                None => {
                    self.lib.mark_missing(t.id);
                    still += 1;
                }
            }
        }
        if !map.is_empty() {
            match pid {
                Some(p) => {
                    let new: Vec<TrackId> = ids.iter().map(|i| *map.get(i).unwrap_or(i)).collect();
                    let _ = self.lib.set_playlist_tracks(p, &new);
                }
                None => {
                    for e in self.queue.items.iter_mut() {
                        if let Some(n) = map.get(&e.id) {
                            e.id = *n;
                        }
                    }
                }
            }
        }
        let found = map.len();
        let what = if pid.is_some() { "playlist" } else { "queue" };
        let msg = match (found, still) {
            (0, 0) => format!("Every song in this {what} is present"),
            (0, s) => format!("Couldn't find {s} song{} in your library", if s == 1 { "" } else { "s" }),
            (f, 0) => format!("Found all {f} moved song{}; the {what} is complete again", if f == 1 { "" } else { "s" }),
            (f, s) => format!("Found {f} moved song{}; {s} still can't be found", if f == 1 { "" } else { "s" }),
        };
        self.toast(&msg);
        self.refresh_playlist_tree();
        self.refresh_main();
        (found, still)
    }
}
