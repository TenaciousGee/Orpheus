// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Left pane: the library tree (Artist > Album > Song), the playlists tree,
//! selection, context actions and drag-and-drop targets.

use super::keys;

/// The library tree lists artists, then their albums by year.
const LIBRARY_TREE_ORDER: &str = "artist, year, album, disc, track";
/// A filter matching this few artists opens them all, so matches show.
const EXPAND_ALL_UP_TO_ARTISTS: usize = 6;
/// Slots in the A-Z strip: "#" (digits and symbols) then A to Z.
const LETTER_SLOTS: usize = 27;
/// Letters typed within this of each other build up one search ("be" for
/// Beatles); after it, typing starts afresh and the hint disappears.
const TYPE_TO_JUMP_RESET_MS: u64 = 1_100;
use super::copy;
use super::*;

const FILTERS: [(&str, &str); 6] = [
    ("", ""),
    ("added<30", "Recently added"),
    ("plays>0", "Most played"),
    ("loved:yes", "Loved"),
    ("rating>=4", "Top rated"),
    ("bits>=24 OR rate>48000", "Hi-res"),
];

pub struct AlbumGroup {
    pub name: String,
    pub year: Option<i32>,
    pub tracks: Vec<Track>,
    /// Network source root ("dlna://…", "smb://…"); empty for local music.
    /// The same album held locally and on a server shows as two albums.
    pub source: String,
}

pub struct ArtistGroup {
    pub name: String,
    pub albums: Vec<AlbumGroup>,
}

impl ArtistGroup {
    fn track_count(&self) -> usize {
        self.albums.iter().map(|a| a.tracks.len()).sum()
    }
}

#[derive(Clone, Copy, Debug)]
pub enum LibNode {
    Artist(usize),
    Album(usize, usize),
    Song(usize, usize, usize),
}

#[derive(Clone, Debug)]
pub enum PlNode {
    Header,
    Playlist(i64, bool),
    Song(TrackId),
}

fn album_key(artist: &str, album: &str, source: &str) -> String {
    format!("{artist}\u{1}{album}\u{1}{source}")
}

/// Slot in the A-Z index: 0 for "#" (digits and symbols), 1 to 26 for A to Z.
fn letter_slot(name: &str) -> usize {
    match name.chars().next().map(|c| c.to_ascii_lowercase()) {
        Some(c @ 'a'..='z') => (c as u8 - b'a') as usize + 1,
        _ => 0,
    }
}

fn source_of(t: &Track) -> String {
    if t.root.contains("://") {
        t.root.clone()
    } else {
        String::new()
    }
}

/// Group tracks (already sorted artist, year, album, disc, track) into a tree.
pub fn group_tracks(tracks: Vec<Track>) -> Vec<ArtistGroup> {
    let mut out: Vec<ArtistGroup> = Vec::new();
    for t in tracks {
        let artist = t.group_artist().to_string();
        let album = if t.album.is_empty() { "Unknown Album".to_string() } else { t.album.clone() };
        if out.last().map(|a| a.name != artist).unwrap_or(true) {
            out.push(ArtistGroup { name: artist, albums: Vec::new() });
        }
        let a = out.last_mut().expect("an artist group was pushed above if needed");
        let source = source_of(&t);
        match a.albums.iter_mut().find(|al| al.name == album && al.source == source) {
            Some(al) => al.tracks.push(t),
            None => a.albums.push(AlbumGroup { name: album, year: t.year, tracks: vec![t], source }),
        }
    }
    // Artists can be split when sorted by year/album first; merge duplicates.
    let mut merged: Vec<ArtistGroup> = Vec::new();
    for g in out {
        match merged.iter_mut().find(|m| m.name.eq_ignore_ascii_case(&g.name)) {
            Some(m) => m.albums.extend(g.albums),
            None => merged.push(g),
        }
    }
    merged.sort_by_key(|a| a.name.to_lowercase());
    for a in &mut merged {
        // Same album in two places: the local copy first.
        a.albums.sort_by(|x, y| (x.year, x.name.to_lowercase(), &x.source).cmp(&(y.year, y.name.to_lowercase(), &y.source)));
    }
    merged
}

impl App {
    // ------------------------------------------------------------------
    // Library tree

    pub(super) fn reload_library_tree(&mut self) {
        let (base, _) = FILTERS[self.lib_filter.min(FILTERS.len() - 1)];
        let q = match (base.is_empty(), self.lib_text.trim().is_empty()) {
            (true, true) => String::new(),
            (true, false) => self.lib_text.clone(),
            (false, true) => base.to_string(),
            // "a OR b" filters must bind as a group before adding the text.
            (false, false) => base.split(" OR ").map(|b| format!("{b} {}", self.lib_text)).collect::<Vec<_>>().join(" OR "),
        };
        let tracks = match self.lib.search(&q, LIBRARY_TREE_ORDER, None) {
            Ok(t) => t,
            // Most likely a half-typed query; show nothing rather than stale results.
            Err(e) => {
                log::debug!("library filter {q:?}: {e:#}");
                Vec::new()
            }
        };
        self.lib_groups = group_tracks(tracks);
        // Filtering: expand everything when the result is small, so matches are visible.
        if !self.lib_text.trim().is_empty() && self.lib_groups.len() <= EXPAND_ALL_UP_TO_ARTISTS {
            for a in &self.lib_groups {
                self.lib_expanded.insert(a.name.clone());
                if a.albums.len() <= 3 {
                    for al in &a.albums {
                        self.lib_expanded.insert(album_key(&a.name, &al.name, &al.source));
                    }
                }
            }
        }
        self.lib_sel.clear();
        self.lib_anchor = None;
        self.flatten_library();
    }

    pub(super) fn flatten_library(&mut self) {
        let mut nodes = Vec::new();
        let mut rows = Vec::new();
        for (ai, a) in self.lib_groups.iter().enumerate() {
            let open = self.lib_expanded.contains(&a.name);
            nodes.push(LibNode::Artist(ai));
            rows.push(TreeRow {
                label: ss(&a.name),
                detail: ss(if a.albums.len() > 1 { format!("{}", a.albums.len()) } else { format!("{}", a.track_count()) }),
                depth: 0,
                expandable: true,
                expanded: open,
                kind: ss("artist"),
                selected: false,
                droppable: false,
                ..Default::default()
            });
            if !open {
                continue;
            }
            for (bi, al) in a.albums.iter().enumerate() {
                let aopen = self.lib_expanded.contains(&album_key(&a.name, &al.name, &al.source));
                nodes.push(LibNode::Album(ai, bi));
                rows.push(TreeRow {
                    label: ss(match al.year {
                        Some(y) => format!("{} ({y})", al.name),
                        None => al.name.clone(),
                    }),
                    detail: ss(al.tracks.len().to_string()),
                    depth: 1,
                    expandable: true,
                    expanded: aopen,
                    kind: ss("album"),
                    badge: ss(if al.source.is_empty() || !self.settings.badges_library {
                        String::new()
                    } else {
                        crate::library::sources::badge(&al.source).unwrap_or_default()
                    }),
                    selected: false,
                    droppable: false,
                    ..Default::default()
                });
                if !aopen {
                    continue;
                }
                for (ti, t) in al.tracks.iter().enumerate() {
                    nodes.push(LibNode::Song(ai, bi, ti));
                    let num = t.track_no.map(|n| format!("{n:02}  ")).unwrap_or_default();
                    rows.push(TreeRow {
                        label: ss(format!("{num}{}", t.display_title())),
                        detail: ss(crate::util::format_duration_ms(t.duration_ms)),
                        depth: 2,
                        expandable: false,
                        expanded: false,
                        kind: ss("song"),
                        selected: false,
                        droppable: false,
                        ..Default::default()
                    });
                }
            }
        }
        for (i, r) in rows.iter_mut().enumerate() {
            r.selected = self.lib_sel.contains(&i);
        }
        add_guides(&mut rows);
        self.lib_nodes = nodes;
        self.lib_model.set_vec(rows);
        // Which letters of the A-Z index have artists.
        let mut letters = [false; LETTER_SLOTS];
        for a in &self.lib_groups {
            letters[letter_slot(&a.name)] = true;
        }
        self.ui.set_lib_letters(ModelRc::from(Rc::new(VecModel::from(letters.to_vec()))));
    }

    /// Scroll the library to the first artist at or after `prefix` (a letter,
    /// the start of a name, or "#" for names starting with a digit or symbol).
    /// With no artist there, the nearest one after it; failing that, the last.
    pub(super) fn jump_to_artist(&mut self, prefix: &str, select: bool) {
        let artists: Vec<(usize, usize)> = self
            .lib_nodes
            .iter()
            .enumerate()
            .filter_map(|(row, n)| if let LibNode::Artist(a) = n { Some((row, *a)) } else { None })
            .collect();
        let Some(&(last_row, _)) = artists.last() else { return };
        let p = prefix.to_lowercase();
        let row = if p == "#" {
            artists.iter().find(|(_, a)| letter_slot(&self.lib_groups[*a].name) == 0).map_or(0, |x| x.0)
        } else {
            // Same order as the tree: names sorted by their lower-case form.
            artists.iter().find(|(_, a)| self.lib_groups[*a].name.to_lowercase() >= p).map_or(last_row, |x| x.0)
        };
        let switched = self.show_library_tab();
        if select {
            self.lib_sel = std::iter::once(row).collect();
            self.lib_anchor = Some(row);
            self.flatten_library();
        }
        if switched {
            // The library list has only just appeared: scroll once it has its size.
            self.pending_jump = Some(row);
        } else {
            self.scroll_library_to(row);
        }
    }

    fn scroll_library_to(&self, row: usize) {
        self.ui.set_lib_jump_row(row as i32);
        self.ui.set_lib_jump_seq(self.ui.get_lib_jump_seq().wrapping_add(1));
    }

    /// Typing in the window: letters and digits (one after another, quickly)
    /// jump to the artist whose name starts that way.
    pub(super) fn type_jump(&mut self, text: &str) -> bool {
        let mut chars = text.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else { return false };
        if !c.is_alphanumeric() || self.lib_groups.is_empty() {
            return false;
        }
        if self.type_at.elapsed() > Duration::from_millis(TYPE_TO_JUMP_RESET_MS) {
            self.type_buf.clear();
        }
        self.type_buf.extend(c.to_lowercase());
        self.type_at = Instant::now();
        let prefix = self.type_buf.clone();
        self.jump_to_artist(&prefix, true);
        // Shown over the list: "B", then "Be", "Bea"…
        let mut hint: String = prefix.chars().take(1).flat_map(char::to_uppercase).collect();
        hint.extend(prefix.chars().skip(1));
        self.ui.set_jump_hint(ss(hint));
        true
    }

    /// Clear the typed-jump hint once typing stops.
    pub(super) fn tick_type_jump(&mut self) {
        if let Some(row) = self.pending_jump.take() {
            self.scroll_library_to(row);
        }
        if !self.ui.get_jump_hint().is_empty() && self.type_at.elapsed() > Duration::from_millis(TYPE_TO_JUMP_RESET_MS) {
            self.ui.set_jump_hint(ss(""));
            self.type_buf.clear();
        }
    }

    /// Bring the Library tab forward; true if it wasn't showing.
    fn show_library_tab(&mut self) -> bool {
        if self.ui.get_left_split() {
            return false;
        }
        if let Some(i) = self.settings.layout.left_tabs.iter().position(|t| t == "Library") {
            if self.ui.get_left_tab() != i as i32 {
                self.ui.set_left_tab(i as i32);
                self.read_layout_from_ui();
                return true;
            }
        }
        false
    }

    fn lib_node_tracks(&self, n: LibNode) -> Vec<&Track> {
        match n {
            LibNode::Artist(a) => self.lib_groups[a].albums.iter().flat_map(|al| al.tracks.iter()).collect(),
            LibNode::Album(a, b) => self.lib_groups[a].albums[b].tracks.iter().collect(),
            LibNode::Song(a, b, t) => vec![&self.lib_groups[a].albums[b].tracks[t]],
        }
    }

    // ------------------------------------------------------------------
    // Playlists tree

    pub(super) fn refresh_playlist_tree(&mut self) {
        let pls = self.lib.playlists().unwrap_or_default();
        let mut nodes = Vec::new();
        let mut rows = Vec::new();
        let header = |label: &str| TreeRow {
            label: ss(label),
            detail: ss(""),
            depth: 0,
            expandable: false,
            expanded: false,
            kind: ss("header"),
            selected: false,
            droppable: false,
            ..Default::default()
        };
        let push_pl = |nodes: &mut Vec<PlNode>,
                       rows: &mut Vec<TreeRow>,
                       id: i64,
                       name: &str,
                       auto: bool,
                       count: String,
                       lib: &Library,
                       expanded: &HashSet<i64>| {
            let open = expanded.contains(&id);
            nodes.push(PlNode::Playlist(id, auto));
            rows.push(TreeRow {
                label: ss(name),
                detail: ss(count),
                depth: 0,
                expandable: true,
                expanded: open,
                kind: ss(if auto { "auto" } else { "playlist" }),
                selected: false,
                droppable: !auto,
                ..Default::default()
            });
            if open {
                for t in lib.playlist_tracks(id).unwrap_or_default() {
                    nodes.push(PlNode::Song(t.id));
                    rows.push(TreeRow {
                        label: ss(format!("{} \u{00B7} {}", t.display_title(), t.display_artist())),
                        detail: ss(if t.missing { "missing".to_string() } else { crate::util::format_duration_ms(t.duration_ms) }),
                        missing: t.missing,
                        depth: 1,
                        expandable: false,
                        expanded: false,
                        kind: ss("song"),
                        selected: false,
                        droppable: false,
                        ..Default::default()
                    });
                }
            }
        };
        nodes.push(PlNode::Header);
        rows.push(header("PLAYLISTS"));
        for p in pls.iter().filter(|p| p.kind == PlaylistKind::Static) {
            push_pl(&mut nodes, &mut rows, p.id, &p.name, false, p.count.to_string(), &self.lib, &self.pl_expanded);
        }
        nodes.push(PlNode::Header);
        rows.push(header("AUTO-PLAYLISTS"));
        for p in pls.iter().filter(|p| p.kind != PlaylistKind::Static) {
            push_pl(&mut nodes, &mut rows, p.id, &p.name, true, String::new(), &self.lib, &self.pl_expanded);
        }
        // Mosaic icons for playlists, built in the background when missing.
        let mut wanted = Vec::new();
        for (i, n) in nodes.iter().enumerate() {
            if let PlNode::Playlist(id, _) = n {
                if let Some((_, img)) = self.pl_icons.get(id) {
                    rows[i].icon = img.clone();
                    rows[i].has_icon = true;
                }
                wanted.push((*id, self.lib.playlist_tracks(*id).unwrap_or_default()));
            }
        }
        add_guides(&mut rows);
        self.pl_sel.retain(|&i| i < rows.len());
        for (i, r) in rows.iter_mut().enumerate() {
            r.selected = self.pl_sel.contains(&i);
        }
        self.pl_nodes = nodes;
        self.pl_model.set_vec(rows);
        self.refresh_playlist_menu();
        // Keep open playlist tabs' titles current.
        self.push_main_tabs();
        self.ensure_playlist_icons(wanted);
    }

    pub(super) fn refresh_playlist_menu(&mut self) {
        self.static_playlists = self
            .lib
            .playlists()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.kind == PlaylistKind::Static)
            .map(|p| (p.id, p.name))
            .collect();
        let names: Vec<SharedString> = self.static_playlists.iter().map(|(_, n)| ss(n)).collect();
        self.ui.set_playlist_names(ModelRc::from(Rc::new(VecModel::from(names))));
    }

    fn pl_node_tracks(&self, n: &PlNode) -> Vec<TrackId> {
        match n {
            PlNode::Playlist(id, _) => self.lib.playlist_tracks(*id).unwrap_or_default().iter().map(|t| t.id).collect(),
            PlNode::Song(id) => vec![*id],
            PlNode::Header => Vec::new(),
        }
    }

    // ------------------------------------------------------------------
    // Selection & activation

    fn sel_mut(&mut self, pane: &str) -> (&mut HashSet<usize>, &mut Option<usize>, Rc<VecModel<TreeRow>>) {
        if pane == keys::drag_source::LIB {
            (&mut self.lib_sel, &mut self.lib_anchor, self.lib_model.clone())
        } else {
            (&mut self.pl_sel, &mut self.pl_anchor, self.pl_model.clone())
        }
    }

    pub(super) fn tree_click(&mut self, pane: &str, i: usize, ctrl: bool, shift: bool) {
        if pane == keys::drag_source::PL && matches!(self.pl_nodes.get(i), Some(PlNode::Header) | None) {
            return;
        }
        let (sel, anchor, model) = self.sel_mut(pane);
        if shift {
            let a = anchor.unwrap_or(i);
            if !ctrl {
                sel.clear();
            }
            for k in a.min(i)..=a.max(i) {
                sel.insert(k);
            }
        } else if ctrl {
            if !sel.remove(&i) {
                sel.insert(i);
            }
            *anchor = Some(i);
        } else {
            sel.clear();
            sel.insert(i);
            *anchor = Some(i);
        }
        let sel = sel.clone();
        for k in 0..model.row_count() {
            let Some(mut r) = model.row_data(k) else { continue };
            let s = sel.contains(&k);
            if r.selected != s {
                r.selected = s;
                model.set_row_data(k, r);
            }
        }
        // Clicking a playlist opens it in the centre panel.
        if pane == keys::drag_source::PL && !ctrl && !shift {
            if let Some(PlNode::Playlist(id, _)) = self.pl_nodes.get(i).cloned() {
                self.open_playlist_tab(id);
            }
        }
    }

    pub(super) fn tree_toggle(&mut self, pane: &str, i: usize) {
        if pane == keys::drag_source::LIB {
            let key = match self.lib_nodes.get(i) {
                Some(LibNode::Artist(a)) => self.lib_groups[*a].name.clone(),
                Some(LibNode::Album(a, b)) => {
                    album_key(&self.lib_groups[*a].name, &self.lib_groups[*a].albums[*b].name, &self.lib_groups[*a].albums[*b].source)
                }
                _ => return,
            };
            if !self.lib_expanded.remove(&key) {
                self.lib_expanded.insert(key);
            }
            self.lib_sel.clear();
            self.flatten_library();
        } else if let Some(PlNode::Playlist(id, _)) = self.pl_nodes.get(i) {
            let id = *id;
            if !self.pl_expanded.remove(&id) {
                self.pl_expanded.insert(id);
            }
            self.pl_sel.clear();
            self.refresh_playlist_tree();
        }
    }

    /// Track ids for the current selection in a pane (in display order, no duplicates).
    pub(super) fn tree_selection_ids(&self, pane: &str) -> Vec<TrackId> {
        let mut sel: Vec<usize> =
            if pane == keys::drag_source::LIB { self.lib_sel.iter().copied().collect() } else { self.pl_sel.iter().copied().collect() };
        sel.sort_unstable();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for i in sel {
            let ids: Vec<TrackId> = if pane == keys::drag_source::LIB {
                self.lib_nodes.get(i).map(|n| self.lib_node_tracks(*n).iter().map(|t| t.id).collect()).unwrap_or_default()
            } else {
                self.pl_nodes.get(i).map(|n| self.pl_node_tracks(n)).unwrap_or_default()
            };
            for id in ids {
                if seen.insert(id) {
                    out.push(id);
                }
            }
        }
        out
    }

    /// Ids for a drag that started on row `i`: the selection if `i` is in it, else just `i`.
    fn drag_ids(&mut self, pane: &str, i: usize) -> Vec<TrackId> {
        let in_sel = if pane == keys::drag_source::LIB { self.lib_sel.contains(&i) } else { self.pl_sel.contains(&i) };
        if !in_sel {
            self.tree_click(pane, i, false, false);
        }
        self.tree_selection_ids(pane)
    }

    /// Double-click: play according to the playback mode.
    pub(super) fn tree_activate(&mut self, pane: &str, i: usize) {
        let before = self.queue.len();
        let before_cur = self.queue.current_id();
        self.tree_activate_inner(pane, i);
        // The queue changed under a playlist tab: bring the queue into view, unless
        // the tab on show is the very playlist that was played.
        let changed = self.queue.len() != before || self.queue.current_id() != before_cur;
        let open_pl = if self.main_tab > 0 { self.main_tabs.get(self.main_tab - 1).copied() } else { None };
        let played_pl = if pane == keys::drag_source::PL {
            self.pl_nodes[..=i.min(self.pl_nodes.len().saturating_sub(1))]
                .iter()
                .rev()
                .find_map(|n| match n {
                    PlNode::Playlist(p, _) => Some(Some(*p)),
                    PlNode::Header => Some(None),
                    _ => None,
                })
                .flatten()
        } else {
            None
        };
        if changed && self.main_tab > 0 && (open_pl.is_none() || open_pl != played_pl) {
            self.select_main_tab(0);
        }
    }

    fn tree_activate_inner(&mut self, pane: &str, i: usize) {
        if pane == keys::drag_source::LIB {
            let Some(node) = self.lib_nodes.get(i).copied() else { return };
            match node {
                // A song plays in the context of its album.
                LibNode::Song(a, b, t) => {
                    let ids: Vec<TrackId> = self.lib_groups[a].albums[b].tracks.iter().map(|t| t.id).collect();
                    if self.mode == PlaybackMode::PlaylistLed {
                        self.play_collection(&ids, t);
                    } else {
                        self.play_collection(&ids[t..=t], 0);
                    }
                }
                n => {
                    let ids: Vec<TrackId> = self.lib_node_tracks(n).iter().map(|t| t.id).collect();
                    self.play_collection(&ids, 0);
                }
            }
        } else {
            let Some(node) = self.pl_nodes.get(i).cloned() else { return };
            match &node {
                PlNode::Header => {}
                PlNode::Song(id) => {
                    // Find the playlist this song row belongs to and play from it.
                    let pl = self.pl_nodes[..i].iter().rev().find_map(|n| if let PlNode::Playlist(p, _) = n { Some(*p) } else { None });
                    let ids: Vec<TrackId> = pl.map(|p| self.pl_node_tracks(&PlNode::Playlist(p, false))).unwrap_or_else(|| vec![*id]);
                    let start = self.pl_nodes[..i].iter().rev().take_while(|n| matches!(n, PlNode::Song(_))).count();
                    if self.mode == PlaybackMode::PlaylistLed {
                        self.play_collection(&ids, start.min(ids.len().saturating_sub(1)));
                    } else {
                        self.play_collection(&[*id], 0);
                    }
                }
                n => {
                    let ids = self.pl_node_tracks(n);
                    if ids.is_empty() {
                        self.toast(copy::NOTHING_MATCHES_YET);
                    }
                    self.play_collection(&ids, 0);
                }
            }
        }
    }

    pub(super) fn tree_context(&mut self, pane: &str, i: usize) {
        self.ctx_pane = pane.to_string();
        let kind = if pane == keys::drag_source::LIB {
            keys::menu_kind::LIBRARY
        } else {
            match self.pl_nodes.get(i) {
                Some(PlNode::Playlist(_, false)) => keys::menu_kind::PLAYLIST,
                Some(PlNode::Playlist(_, true)) => keys::menu_kind::AUTO_PLAYLIST,
                _ => keys::menu_kind::LIBRARY,
            }
        };
        self.ui.set_menu_kind(ss(kind));
    }

    fn ctx_playlist(&self) -> Option<(i64, bool)> {
        if self.ctx_pane != keys::drag_source::PL {
            return None;
        }
        let i = *self.pl_sel.iter().min()?;
        match self.pl_nodes.get(i) {
            Some(PlNode::Playlist(id, auto)) => Some((*id, *auto)),
            _ => None,
        }
    }

    pub(super) fn tree_action(&mut self, act: &str) {
        let pane = self.ctx_pane.clone();
        match act {
            keys::tree_menu::REPLACE => {
                let ids = self.tree_selection_ids(&pane);
                self.queue.replace(&ids, 0);
                self.play_current();
                self.after_queue_change();
            }
            keys::tree_menu::PLAY_NEXT => {
                let ids = self.tree_selection_ids(&pane);
                self.queue.play_next(&ids);
                self.after_queue_change();
                self.toast(&copy::will_play_next(ids.len()));
            }
            keys::tree_menu::QUEUE => {
                let ids = self.tree_selection_ids(&pane);
                self.add_to_queue(&ids);
            }
            keys::tree_menu::NEW_PLAYLIST => {
                self.pending_new_playlist = self.tree_selection_ids(&pane);
                self.prompt("new-playlist", "New playlist from selection", "");
            }
            keys::tree_menu::OPEN => {
                if let Some((id, _)) = self.ctx_playlist() {
                    self.open_playlist_tab(id);
                }
            }
            keys::tree_menu::RG => {
                let ids = self.tree_selection_ids(&pane);
                self.calc_replaygain(ids, true);
            }
            keys::tree_menu::TAGS => {
                let ids = self.tree_selection_ids(&pane);
                self.open_tag_editor(&ids);
            }
            keys::tree_menu::ART => {
                if let Some(t) = self.tree_selection_ids(&pane).first().and_then(|id| self.lib.get(*id)) {
                    self.fetch_art(t, true);
                    self.toast(copy::LOOKING_FOR_ARTWORK);
                }
            }
            keys::tree_menu::EDIT => {
                if let Some((id, _)) = self.ctx_playlist() {
                    self.open_auto(id);
                }
            }
            keys::tree_menu::RENAME => {
                if let Some((id, _)) = self.ctx_playlist() {
                    let name = self.lib.playlist(id).map(|p| p.name).unwrap_or_default();
                    self.prompt(&format!("rename:{id}"), "Rename playlist", &name);
                }
            }
            keys::tree_menu::REBUILD => {
                if let Some((id, false)) = self.ctx_playlist() {
                    self.rebuild_from_library(Some(id));
                }
            }
            keys::tree_menu::EXPORT => {
                if let Some((id, _)) = self.ctx_playlist() {
                    self.export_playlist(id);
                }
            }
            keys::tree_menu::DELETE => {
                if let Some((id, _)) = self.ctx_playlist() {
                    self.lib_write(copy::SAVING_PLAYLIST_DELETION, |lib| lib.delete_playlist(id));
                    if let Some(pos) = self.main_tabs.iter().position(|&p| p == id) {
                        self.close_main_tab(pos + 1);
                    }
                    self.pl_sel.clear();
                    self.refresh_playlist_tree();
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------
    // Drag and drop

    /// Resolve a drag payload to track ids. `rows:` payloads resolve to the
    /// selected rows of the current centre view.
    fn payload_ids(&mut self, d: &slint::DataTransfer) -> (String, Vec<TrackId>) {
        let text = d.plain_text().map(|s| s.to_string()).unwrap_or_default();
        let Some((kind, idx)) = parse_drag_payload(&text) else {
            log::debug!("ignoring a drop that isn't ours: {text:?}");
            return (String::new(), Vec::new());
        };
        let ids = match kind {
            keys::drag_source::LIB | keys::drag_source::PL => self.drag_ids(kind, idx),
            keys::drag_source::ROWS => self.selected_ids(idx),
            _ => Vec::new(),
        };
        (kind.to_string(), ids)
    }

    pub(super) fn drop_on_main(&mut self, d: &slint::DataTransfer, at: usize) {
        // Files from a file manager.
        if d.has_file_paths() && !d.has_plain_text() {
            let paths: Vec<PathBuf> = d.file_paths().map(|p| p.into_iter().map(PathBuf::from).collect()).unwrap_or_default();
            let ids = self.ids_for_paths(&paths);
            self.insert_into_view(at, &ids);
            return;
        }
        let text = d.plain_text().map(|s| s.to_string()).unwrap_or_default();
        if let Some((keys::drag_source::ROWS, i)) = parse_drag_payload(&text) {
            // Reorder within the current view.
            let mut sel: Vec<usize> = if self.selection.contains(&i) { self.selection.iter().copied().collect() } else { vec![i] };
            sel.sort_unstable();
            self.move_rows(&sel, at);
            return;
        }
        let (_, ids) = self.payload_ids(d);
        self.insert_into_view(at, &ids);
    }

    pub(super) fn drop_on_playlist(&mut self, d: &slint::DataTransfer, row: usize) {
        let Some(PlNode::Playlist(pid, false)) = self.pl_nodes.get(row).cloned() else { return };
        let ids = if d.has_file_paths() && !d.has_plain_text() {
            let paths: Vec<PathBuf> = d.file_paths().map(|p| p.into_iter().map(PathBuf::from).collect()).unwrap_or_default();
            self.ids_for_paths(&paths)
        } else {
            self.payload_ids(d).1
        };
        if ids.is_empty() {
            return;
        }
        let name = self.lib.playlist(pid).map(|p| p.name).unwrap_or_default();
        self.add_ids_to_playlist(pid, &ids, &name);
    }

    pub(super) fn drop_on_tab(&mut self, d: &slint::DataTransfer, to: usize) {
        let text = d.plain_text().map(|s| s.to_string()).unwrap_or_default();
        let Some(from) = text.strip_prefix("tab:").and_then(|s| s.parse::<usize>().ok()) else { return };
        let tabs = &mut self.settings.layout.left_tabs;
        if from < tabs.len() && to < tabs.len() && from != to {
            let active = tabs[self.settings.layout.left_tab.min(tabs.len() - 1)].clone();
            let t = tabs.remove(from);
            tabs.insert(to, t);
            self.settings.layout.left_tab = tabs.iter().position(|t| *t == active).unwrap_or(0);
            self.push_left_layout();
        }
    }

    pub(super) fn push_left_layout(&mut self) {
        let l = &self.settings.layout;
        let tabs: Vec<SharedString> = l.left_tabs.iter().map(ss).collect();
        self.ui.set_left_tabs(ModelRc::from(Rc::new(VecModel::from(tabs))));
        self.ui.set_left_tab(l.left_tab as i32);
        self.ui.set_left_split(l.left_split);
        self.ui.set_left_split_ratio(l.left_split_ratio);
    }

    pub(super) fn read_left_layout(&mut self) {
        let l = &mut self.settings.layout;
        l.left_tab = self.ui.get_left_tab().max(0) as usize;
        l.left_split = self.ui.get_left_split();
        l.left_split_ratio = self.ui.get_left_split_ratio();
    }

    /// Library ids for files dropped from outside (adding them to the library if needed).
    fn ids_for_paths(&mut self, paths: &[PathBuf]) -> Vec<TrackId> {
        let mut ids = Vec::new();
        for p in paths {
            let files: Vec<PathBuf> = if p.is_dir() {
                let mut v: Vec<PathBuf> = walkdir::WalkDir::new(p)
                    .into_iter()
                    .filter_map(|e| e.ok())
                    .map(|e| e.into_path())
                    .filter(|f| crate::model::is_audio_file(f))
                    .collect();
                v.sort();
                v
            } else {
                vec![p.clone()]
            };
            for f in files {
                let f = std::fs::canonicalize(&f).unwrap_or(f);
                if crate::playlist::m3u::is_playlist_file(&f) {
                    if let Ok(entries) = m3u::import(&f) {
                        for e in entries {
                            if let Some(t) = self.lib.find_by_path(&e.path, e.cue_index.unwrap_or(0)) {
                                ids.push(t.id);
                            } else if let Ok(v) = crate::library::scan::add_single(&self.lib, &e.path) {
                                ids.extend(v);
                            }
                        }
                    }
                    continue;
                }
                match self.lib.find_by_path(&f, 0) {
                    Some(t) => ids.push(t.id),
                    None => match crate::library::scan::add_single(&self.lib, &f) {
                        Ok(v) => ids.extend(v),
                        Err(e) => log::warn!("cannot open {}: {e:#}", f.display()),
                    },
                }
            }
        }
        ids
    }

    /// Play files or folders given on the command line ("Open With").
    pub fn open_paths(&mut self, paths: &[PathBuf]) {
        let ids = self.ids_for_paths(paths);
        if !ids.is_empty() {
            self.play_collection(&ids, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: i64, artist: &str, album: &str, year: i32, n: u32) -> Track {
        Track { id, artist: artist.into(), album: album.into(), year: Some(year), track_no: Some(n), ..Default::default() }
    }

    #[test]
    fn groups_artists_albums_and_merges_split_artists() {
        let g = group_tracks(vec![
            t(1, "Bill Evans", "Sunday at the Village Vanguard", 1961, 1),
            t(2, "Bill Evans", "Sunday at the Village Vanguard", 1961, 2),
            t(3, "Bill Evans", "Portrait in Jazz", 1960, 1),
            t(4, "aurora fields", "Northern Drift", 2019, 1),
            t(5, "Bill evans", "Explorations", 1961, 1),
        ]);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].name, "aurora fields");
        let be = &g[1];
        assert_eq!(be.albums.len(), 3);
        assert_eq!(be.albums[0].name, "Portrait in Jazz");
        assert_eq!(be.albums.iter().find(|a| a.name.starts_with("Sunday")).unwrap().tracks.len(), 2);
    }
}

/// Work out the branch lines for each row of a tree from the rows' depths.
/// Each row gets one entry per level: 0 nothing, 1 a line passing by,
/// 2 a branch to this row with more siblings below, 3 the last branch.
pub(super) fn add_guides(rows: &mut [TreeRow]) {
    let max = rows.iter().map(|r| r.depth.max(0) as usize).max().unwrap_or(0);
    let mut cont = vec![false; max + 2];
    for r in rows.iter_mut().rev() {
        let d = if r.kind == "header" { 0 } else { r.depth.max(0) as usize };
        let mut g: Vec<i32> = Vec::with_capacity(d);
        for l in 1..=d {
            g.push(if l < d {
                cont[l] as i32
            } else if cont[d] {
                2
            } else {
                3
            });
        }
        r.guides = ModelRc::from(Rc::new(VecModel::from(g)));
        // This row continues its own level for the rows above it; deeper levels end here.
        cont[d] = r.kind != "header";
        for c in cont.iter_mut().skip(d + 1) {
            *c = false;
        }
        if r.kind == "header" {
            cont[0] = false;
        }
    }
}

/// Split a drag payload made by the UI's `make-drag("<source>:<index>")`
/// into its source key and row index. Anything else (text dragged in from
/// another app) gives `None`.
fn parse_drag_payload(text: &str) -> Option<(&str, usize)> {
    let (source, index) = text.split_once(':')?;
    Some((source, index.parse().ok()?))
}

#[cfg(test)]
mod drag_tests {
    use super::*;

    #[test]
    fn drag_payloads_parse_strictly() {
        assert_eq!(parse_drag_payload("rows:12"), Some(("rows", 12)));
        assert_eq!(parse_drag_payload("lib:0"), Some(("lib", 0)));
        assert_eq!(parse_drag_payload("rows:"), None);
        assert_eq!(parse_drag_payload("hello"), None);
    }
}
