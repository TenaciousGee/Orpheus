// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Everything that talks to the network.
//!
//! - [`artwork`]: cover art from folders and tags, then MusicBrainz / Cover
//!   Art Archive and iTunes, cached on disc.
//! - [`lyrics`]: lyrics from sidecar files and tags, then LRCLIB.
//! - [`upnp`]: finding and controlling network players (Sonos and other UPnP
//!   renderers), and the streaming server they fetch music from.
//! - [`dlna`]: reading the libraries of DLNA/UPnP media servers such as Plex.
//! - [`jellyfin`]: reading Jellyfin servers through Jellyfin's own API.
//!
//! HTTP clients, user agents and timeouts are shared through `crate::net`.

pub mod artwork;
pub mod dlna;
pub mod jellyfin;
pub mod lyrics;
pub mod upnp;
