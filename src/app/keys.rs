// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! The action keys the Slint UI sends to Rust callbacks.
//!
//! Slint callbacks pass plain strings (`row-action("play-next")`), so each
//! one is named here once and the handlers match on these constants rather
//! than repeating the text. The test at the bottom checks that every key
//! still appears in ui/*.slint, so renaming one on either side without the
//! other fails the build's tests instead of silently doing nothing.

/// Buttons on the Settings > Network page (`net-action`).
pub mod network {
    pub const SEARCH: &str = "search";
    pub const SYNC: &str = "sync";
    pub const ADD: &str = "add";
    pub const REMOVE: &str = "remove";
    pub const SIGN_IN: &str = "signin";
}

/// Controls on the Sound page (`dsp-set`).
pub mod sound {
    pub const ENABLED: &str = "enabled";
    pub const EQ: &str = "eq";
    pub const PREAMP: &str = "preamp";
    pub const CROSSFEED: &str = "crossfeed";
    pub const BALANCE: &str = "balance";
    pub const WIDTH: &str = "width";
}

/// Theme preset buttons on the Appearance page (`theme-action`).
pub mod theme {
    pub const SAVE: &str = "save";
    pub const DELETE: &str = "delete";
    pub const EXPORT: &str = "export";
    pub const IMPORT: &str = "import";
}

/// The right-click menu on track rows (`row-action`).
pub mod row_menu {
    pub const PLAY: &str = "play";
    pub const PLAY_NEXT: &str = "play-next";
    pub const QUEUE: &str = "queue";
    pub const NEW_PLAYLIST: &str = "new-playlist";
    pub const REMOVE: &str = "remove";
    pub const RG_TRACK: &str = "rg-track";
    pub const RG_ALBUM: &str = "rg-album";
    pub const TAGS: &str = "tags";
    pub const ART: &str = "art";
}

/// The menu above the queue or playlist being shown (`view-action`).
pub mod view_menu {
    pub const CLEAR_UPCOMING: &str = "clear-upcoming";
    pub const CLEAR_ALL: &str = "clear-all";
    pub const PLAY: &str = "play";
    pub const QUEUE: &str = "queue";
    pub const SAVE_AS_PLAYLIST: &str = "save-as-playlist";
    pub const REBUILD: &str = "rebuild";
    pub const EXPORT: &str = "export";
}

/// Buttons in the tag editor (`tags-action`).
pub mod tag_editor {
    pub const COVER_SET: &str = "cover-set";
    pub const COVER_REMOVE: &str = "cover-remove";
    pub const SAVE: &str = "save";
}

/// The right-click menu in the library and playlist trees (`tree-action`).
pub mod tree_menu {
    pub const REPLACE: &str = "replace";
    pub const PLAY_NEXT: &str = "play-next";
    pub const QUEUE: &str = "queue";
    pub const NEW_PLAYLIST: &str = "new-playlist";
    pub const OPEN: &str = "open";
    pub const RG: &str = "rg";
    pub const TAGS: &str = "tags";
    pub const ART: &str = "art";
    pub const EDIT: &str = "edit";
    pub const RENAME: &str = "rename";
    pub const REBUILD: &str = "rebuild";
    pub const EXPORT: &str = "export";
    pub const DELETE: &str = "delete";
}

/// Where a drag started; the first part of a drag payload. Also the names of the two trees.
pub mod drag_source {
    pub const LIB: &str = "lib";
    pub const PL: &str = "pl";
    pub const ROWS: &str = "rows";
}

/// Buttons under the playlist tree (`pl-button`).
pub mod playlist_button {
    pub const NEW: &str = "new";
    pub const AUTO: &str = "auto";
    pub const IMPORT: &str = "import";
}

/// Actions on the now-playing panel (`now-action`).
pub mod now_playing {
    pub const FETCH_ART: &str = "fetch-art";
    pub const FETCH_LYRICS: &str = "fetch-lyrics";
}

/// Visualiser panes that can be shown or hidden (`toggle-visual`).
pub mod visual {
    pub const SPECTRUM: &str = "spectrum";
    pub const SPECTROGRAM: &str = "spectrogram";
    pub const SCOPE: &str = "scope";
    pub const RADIAL: &str = "radial";
    pub const NEEDLES: &str = "needles";
}

/// Which tree context menu to show (`menu-kind`).
pub mod menu_kind {
    pub const LIBRARY: &str = "lib";
    pub const PLAYLIST: &str = "playlist";
    pub const AUTO_PLAYLIST: &str = "auto";
}

/// Saved-layout buttons (`layout-action`).
pub mod layout {
    pub const SAVE: &str = "save";
    pub const DELETE: &str = "delete";
}

/// Track list columns that can be sorted; " desc" may follow (`sort-key`).
pub mod sort_column {
    pub const TITLE: &str = "title";
    pub const ARTIST: &str = "artist";
    pub const ALBUM: &str = "album";
    pub const RATING: &str = "rating";
    pub const DURATION: &str = "duration";
    pub const TRACK: &str = "track";
}

#[cfg(test)]
mod tests {
    /// Every key, with the module it belongs to (for the failure message).
    const ALL: &[(&str, &str)] = &[
        ("network", super::network::SEARCH),
        ("network", super::network::SYNC),
        ("network", super::network::ADD),
        ("network", super::network::REMOVE),
        ("network", super::network::SIGN_IN),
        ("sound", super::sound::ENABLED),
        ("sound", super::sound::EQ),
        ("sound", super::sound::PREAMP),
        ("sound", super::sound::CROSSFEED),
        ("sound", super::sound::BALANCE),
        ("sound", super::sound::WIDTH),
        ("theme", super::theme::SAVE),
        ("theme", super::theme::DELETE),
        ("theme", super::theme::EXPORT),
        ("theme", super::theme::IMPORT),
        ("row_menu", super::row_menu::PLAY),
        ("row_menu", super::row_menu::PLAY_NEXT),
        ("row_menu", super::row_menu::QUEUE),
        ("row_menu", super::row_menu::NEW_PLAYLIST),
        ("row_menu", super::row_menu::REMOVE),
        ("row_menu", super::row_menu::RG_TRACK),
        ("row_menu", super::row_menu::RG_ALBUM),
        ("row_menu", super::row_menu::TAGS),
        ("row_menu", super::row_menu::ART),
        ("view_menu", super::view_menu::CLEAR_UPCOMING),
        ("view_menu", super::view_menu::CLEAR_ALL),
        ("view_menu", super::view_menu::PLAY),
        ("view_menu", super::view_menu::QUEUE),
        ("view_menu", super::view_menu::SAVE_AS_PLAYLIST),
        ("view_menu", super::view_menu::REBUILD),
        ("view_menu", super::view_menu::EXPORT),
        ("tag_editor", super::tag_editor::COVER_SET),
        ("tag_editor", super::tag_editor::COVER_REMOVE),
        ("tag_editor", super::tag_editor::SAVE),
        ("tree_menu", super::tree_menu::REPLACE),
        ("tree_menu", super::tree_menu::PLAY_NEXT),
        ("tree_menu", super::tree_menu::QUEUE),
        ("tree_menu", super::tree_menu::NEW_PLAYLIST),
        ("tree_menu", super::tree_menu::OPEN),
        ("tree_menu", super::tree_menu::RG),
        ("tree_menu", super::tree_menu::TAGS),
        ("tree_menu", super::tree_menu::ART),
        ("tree_menu", super::tree_menu::EDIT),
        ("tree_menu", super::tree_menu::RENAME),
        ("tree_menu", super::tree_menu::REBUILD),
        ("tree_menu", super::tree_menu::EXPORT),
        ("tree_menu", super::tree_menu::DELETE),
        ("drag_source", super::drag_source::LIB),
        ("drag_source", super::drag_source::PL),
        ("drag_source", super::drag_source::ROWS),
        ("playlist_button", super::playlist_button::NEW),
        ("playlist_button", super::playlist_button::AUTO),
        ("playlist_button", super::playlist_button::IMPORT),
        ("now_playing", super::now_playing::FETCH_ART),
        ("now_playing", super::now_playing::FETCH_LYRICS),
        ("visual", super::visual::SPECTRUM),
        ("visual", super::visual::SPECTROGRAM),
        ("visual", super::visual::SCOPE),
        ("visual", super::visual::RADIAL),
        ("visual", super::visual::NEEDLES),
        ("menu_kind", super::menu_kind::LIBRARY),
        ("menu_kind", super::menu_kind::PLAYLIST),
        ("menu_kind", super::menu_kind::AUTO_PLAYLIST),
        ("layout", super::layout::SAVE),
        ("layout", super::layout::DELETE),
        ("sort_column", super::sort_column::TITLE),
        ("sort_column", super::sort_column::ARTIST),
        ("sort_column", super::sort_column::ALBUM),
        ("sort_column", super::sort_column::RATING),
        ("sort_column", super::sort_column::DURATION),
        ("sort_column", super::sort_column::TRACK),
    ];

    #[test]
    fn every_key_is_sent_by_the_ui() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut slint = String::new();
        for entry in std::fs::read_dir(&dir).expect("ui folder") {
            let path = entry.expect("ui entry").path();
            if path.extension().is_some_and(|e| e == "slint") {
                slint.push_str(&std::fs::read_to_string(&path).expect("readable .slint file"));
            }
        }
        let missing: Vec<String> = ALL
            .iter()
            .filter(|(_, key)| !slint.contains(&format!("\"{key}\"")) && !slint.contains(&format!("\"{key}:")))
            .map(|(m, key)| format!("{m}::{key}"))
            .collect();
        assert!(missing.is_empty(), "keys not found in ui/*.slint: {missing:?}");
    }
}
