// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Lists of tracks that live outside the library database.
//!
//! - [`queue`]: the play queue, with shuffle, repeat and "play next", saved
//!   between runs as JSON.
//! - [`m3u`]: importing and exporting M3U/M3U8 playlist files.
//!
//! Saved playlists and auto-playlists are stored in the library database
//! (see `library::Library`), not here.

pub mod m3u;
pub mod queue;
