// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Every message the app shows in a toast or the status line, in one place.
//!
//! Keeping the wording here (rather than scattered through the handlers)
//! makes it easy to review the tone, fix a typo once, and translate the app
//! later. Fixed text is a `const`; text with values in it is a small pure
//! function, so the wording and its plurals can be unit-tested.

use crate::util::plural;
use std::fmt::Display;

/// A name in curly quotes, as the app shows playlist, theme and layout names.
pub fn quoted(name: &str) -> String {
    format!("\u{201C}{name}\u{201D}")
}

// ---- Playback ---------------------------------------------------------------

pub fn playback_mode(mode: crate::model::PlaybackMode) -> &'static str {
    match mode {
        crate::model::PlaybackMode::QueueLed => "Queue-led: Play adds to your queue and starts it",
        crate::model::PlaybackMode::PlaylistLed => "Playlist-led: Play replaces the queue with the album or playlist",
    }
}

// ---- Library and queue ---------------------------------------------------

pub const LOOKING_FOR_ARTWORK: &str = "Looking for artwork\u{2026}";
pub const NOTHING_MATCHES_YET: &str = "Nothing in your library matches that yet";
pub const QUEUE_EMPTY: &str = "The queue is empty: double-click or drag something from the library";
pub const PLAYING_TRACK_STAYS: &str = "The playing track stays in the queue";
pub const AUTO_PLAYLIST_IS_QUERY: &str = "Auto-playlists are defined by their query; edit the query instead";

pub fn added_to_queue(n: usize) -> String {
    format!("Added {} to the queue", plural(n, "track"))
}

pub fn added_to_playlist(n: usize) -> String {
    format!("Added {} to the playlist", plural(n, "track"))
}

pub fn added_to_named_playlist(n: usize, name: &str) -> String {
    format!("Added {} to {}", plural(n, "track"), quoted(name))
}

pub fn queued(n: usize) -> String {
    format!("Queued {}", plural(n, "track"))
}

pub fn will_play_next(n: usize) -> String {
    format!("{} will play next", plural(n, "track"))
}

pub fn track_missing(title: &str) -> String {
    format!("{} can't be found; it may have been moved or deleted", quoted(title))
}

/// The result of "Rebuild from library" on a playlist or the queue.
pub fn rebuild_result(found: usize, still_missing: usize, is_playlist: bool) -> String {
    let what = if is_playlist { "playlist" } else { "queue" };
    match (found, still_missing) {
        (0, 0) => format!("Every song in this {what} is present"),
        (0, s) => format!("Couldn't find {} in your library", plural(s, "song")),
        (f, 0) => format!("Found all {}; the {what} is complete again", plural(f, "moved song")),
        (f, s) => format!("Found {}; {s} still can't be found", plural(f, "moved song")),
    }
}

/// The summary under the library: "1,234 tracks · 2 folders · 1 network source".
pub fn library_summary(tracks: u64, folders: usize, network_sources: usize) -> String {
    let mut text = format!("{} \u{00B7} {}", plural(tracks, "track"), plural(folders, "folder"));
    if network_sources > 0 {
        text.push_str(&format!(" \u{00B7} {}", plural(network_sources, "network source")));
    }
    text
}

pub fn removed_source(name: &str) -> String {
    format!("Removed {name} from the library")
}

/// What a failed library write was saving, for [`could_not_save_change`].
pub const SAVING_RATING: &str = "the rating";
pub const SAVING_LOVED: &str = "the loved mark";
pub const SAVING_PLAYLIST: &str = "the playlist";
pub const SAVING_PLAYLIST_NAME: &str = "the playlist name";
pub const SAVING_AUTO_PLAYLIST: &str = "the auto-playlist";
pub const SAVING_PLAYLIST_DELETION: &str = "the deletion";

pub fn could_not_save_change(what: &str, e: impl Display) -> String {
    format!("Couldn't save {what}: {e}")
}

// ---- Scanning --------------------------------------------------------------

/// Scan progress: "Scanning 120/4000  01 So What.flac".
pub fn scanning(done: usize, total: usize, current_path: &str) -> String {
    format!("Scanning {done}/{total}  {}", current_path.rsplit('/').next().unwrap_or(""))
}

pub fn library_updated(changed: usize, gone: u64) -> String {
    let mut msg = format!("Library updated: {changed} new or changed");
    if gone > 0 {
        msg.push_str(&format!(", {gone} no longer found"));
    }
    msg
}

pub fn scan_complete(changed: usize) -> String {
    format!("Library scan complete: {changed} new or updated tracks")
}

pub fn scan_failed(e: impl Display) -> String {
    format!("Scan failed: {e}")
}

pub fn playlists_now_broken(n: usize) -> String {
    let (has, which) = if n == 1 { ("has", "it") } else { ("have", "one") };
    format!("{} now {has} songs that can't be found. Open {which} and choose Rebuild from library.", plural(n, "playlist"))
}

// ---- Playlists -------------------------------------------------------------

pub fn playlist_created(name: &str, tracks: usize) -> String {
    format!("Created {} with {}", quoted(name), plural(tracks, "track"))
}

pub fn could_not_create_playlist(e: impl Display) -> String {
    format!("Could not create playlist: {e}")
}

pub fn could_not_add(e: impl Display) -> String {
    format!("Could not add: {e}")
}

pub fn could_not_save(e: impl Display) -> String {
    format!("Could not save: {e}")
}

pub fn exported_playlist(tracks: usize, dest: impl Display) -> String {
    format!("Exported {} to {dest}", plural(tracks, "track"))
}

pub fn export_failed(e: impl Display) -> String {
    format!("Export failed: {e}")
}

pub fn import_failed(e: impl Display) -> String {
    format!("Import failed: {e}")
}

pub fn imported_playlist(tracks: usize, missing: usize) -> String {
    if missing > 0 {
        format!("Imported {} ({missing} not found)", plural(tracks, "track"))
    } else {
        format!("Imported {}", plural(tracks, "track"))
    }
}

// ---- Layouts and themes ----------------------------------------------------

pub fn built_in_layout(name: &str) -> String {
    format!("{} is a built-in layout. Please choose another name.", quoted(name))
}

pub fn layout_saved(name: &str, replaced: bool) -> String {
    if replaced {
        format!("Updated the {} layout", quoted(name))
    } else {
        format!("Saved the {} layout", quoted(name))
    }
}

pub fn layout_deleted(name: &str) -> String {
    format!("Deleted the {} layout", quoted(name))
}

pub fn cannot_open_visualiser(e: impl Display) -> String {
    format!("Cannot open visualiser window: {e}")
}

pub const HEX_COLOUR_HELP: &str = "Colours are written as hex, for example #1a2b3c";

pub fn built_in_theme(name: &str) -> String {
    format!("{} is a built-in theme. Please choose another name.", quoted(name))
}

pub fn preset_saved(name: &str, replaced: bool) -> String {
    if replaced {
        format!("Updated the {} preset", quoted(name))
    } else {
        format!("Saved {} as a theme preset", quoted(name))
    }
}

pub fn preset_deleted(name: &str) -> String {
    format!("Deleted the {} preset", quoted(name))
}

pub fn exported_theme(name: &str) -> String {
    format!("Exported {}", quoted(name))
}

pub fn could_not_export(e: impl Display) -> String {
    format!("Could not export: {e}")
}

pub fn imported_theme(name: &str) -> String {
    format!("Imported {}", quoted(name))
}

pub fn not_a_theme_file(e: impl Display) -> String {
    format!("That isn't an Orpheus theme file ({e})")
}

/// An imported theme whose name clashes with a built-in one.
pub fn imported_name(name: &str) -> String {
    format!("{name} (imported)")
}

pub fn customised_theme(base: &str) -> String {
    format!("{base} (customised)")
}

// ---- File dialogs -------------------------------------------------------------

pub const DIALOG_EXPORT_THEME: &str = "Export theme";
pub const DIALOG_IMPORT_THEME: &str = "Import theme";
pub const DIALOG_EXPORT_PLAYLIST: &str = "Export playlist";
pub const DIALOG_IMPORT_PLAYLIST: &str = "Import playlist";
pub const DIALOG_ADD_FOLDER: &str = "Add music folder";
pub const DIALOG_CHOOSE_COVER: &str = "Choose cover art";
pub const FILTER_THEME: &str = "Orpheus theme";
pub const FILTER_M3U8: &str = "M3U8 playlist (UTF-8)";
pub const FILTER_M3U: &str = "M3U playlist";
pub const FILTER_PLAYLISTS: &str = "Playlists";
pub const FILTER_IMAGES: &str = "Images";

// ---- Outputs and rooms -----------------------------------------------------

pub const SETTINGS_SAVED: &str = "Settings saved";
pub const NETWORK_PLAYERS_FOUND: &str = "Network players found";
pub const NO_NETWORK_PLAYERS: &str = "No network players found";
pub const ROOMS_NEED_SONOS: &str = "Rooms are available while playing to a Sonos player";
pub const ROOM_LEADS_GROUP: &str = "This room leads the group. To move the music elsewhere, choose another output.";
pub const NO_ROOMS_FOUND: &str = "No rooms found";

pub fn network_players_scan(found: usize) -> &'static str {
    if found > 0 {
        NETWORK_PLAYERS_FOUND
    } else {
        NO_NETWORK_PLAYERS
    }
}

pub fn streaming_server_failed(port: u16, e: impl Display) -> String {
    format!("Cannot start the streaming server on port {port}: {e}")
}

pub fn cannot_reach(player: &str, e: impl Display) -> String {
    format!("Cannot reach {player}: {e}")
}

pub fn now_playing_through(player: &str) -> String {
    format!("Now playing through {player}")
}

pub fn output_selected(name: &str) -> String {
    format!("Output: {name}")
}

pub fn looking_for_player(name: &str) -> String {
    format!("Looking for {name} on the network\u{2026}")
}

pub fn network_player_error(e: impl Display) -> String {
    format!("Network player: {e}")
}

pub fn rooms_note(playing: usize, total: usize) -> String {
    format!("{playing} of {} playing. Tick a room to add it; the main slider sets the whole group's volume.", plural(total, "room"))
}

// ---- Sound -----------------------------------------------------------------

pub const NO_LADSPA_PLUGINS: &str =
    "No LADSPA plugins found. Install some (for example the swh-plugins or tap-plugins package) and try again.";

/// The level change the equaliser applies, shown under its preamp slider.
pub fn eq_level(db: f32) -> String {
    if db.abs() < 0.05 {
        "Level unchanged".to_string()
    } else {
        format!("Level {db:+.1} dB")
    }
}

// ---- Tag editing -----------------------------------------------------------

pub const REMOTE_TAGS_READ_ONLY: &str = "Songs on media servers and network shares can't be edited from here";
pub const MISSING_TAGS_READ_ONLY: &str = "Those songs can't be found, so their tags can't be edited";
pub const CUE_TAGS_READ_ONLY: &str = "Songs from a CUE sheet are named by the .cue file, so edit that instead";
pub const IMAGE_UNREADABLE: &str = "That image couldn't be read";
pub const NOTHING_CHANGED: &str = "Nothing was changed";

pub const COVER_WILL_BE_REMOVED: &str = "The cover will be removed when you save";

pub fn new_cover(file_name: &str) -> String {
    format!("New cover: {file_name}")
}

pub fn saving_tags(n: usize) -> String {
    format!("Saving tags for {}\u{2026}", plural(n, "song"))
}

pub fn tags_saved(n: usize) -> String {
    format!("Saved tags for {}", plural(n, "song"))
}

pub fn tags_partly_saved(saved: usize, failed: usize, first_error: &str) -> String {
    format!("Saved {saved}; {failed} couldn't be written ({first_error})")
}

// ---- Network sources (Settings > Network) ---------------------------------

pub const READING: &str = "Reading\u{2026}";
pub const READ_AT_NEXT_SCAN: &str = "Will be read at the next library scan";
pub const GENERIC_MEDIA_SERVER: &str = "Media server";
pub const GUEST_USER: &str = "guest";
pub const NO_MEDIA_SERVERS: &str = "No media servers answered. If yours is on another subnet or behind a firewall, add it by address.";
pub const SHARE_ADDRESS_HELP: &str = "Enter the share as smb://server/share (a folder inside it is fine too).";
pub const SHARE_ALREADY_ADDED: &str = "That share is already in your library.";

pub fn songs_in_library(n: usize) -> String {
    format!("In your library \u{00B7} {}", plural(n, "song"))
}

pub fn media_server_at(kind: &str, host: &str) -> String {
    format!("{kind} at {host}")
}

pub fn signed_in_as(detail: &str, user: &str) -> String {
    format!("{detail} \u{00B7} signed in as {user}")
}

pub fn media_servers_found(n: usize) -> String {
    if n == 0 {
        NO_MEDIA_SERVERS.to_string()
    } else {
        format!("Found {}.", plural(n, "media server"))
    }
}

const ADDING_PREFIX: &str = "Adding ";
const CONNECTED_PREFIX: &str = "Connected to ";

pub fn adding_server(name: &str) -> String {
    format!("{ADDING_PREFIX}{name}: its music will appear in the library shortly.")
}

/// Is the Network page's status one of the "in progress" messages that a
/// finished scan replaces?
pub fn is_transient_net_status(status: &str) -> bool {
    status.starts_with(ADDING_PREFIX) || status.starts_with(CONNECTED_PREFIX)
}

pub fn looking_for_server(addr: &str) -> String {
    format!("Looking for a media server at {addr}\u{2026}")
}

pub fn shares_need(e: impl Display) -> String {
    format!("Network shares need {e}")
}

pub const SERVER_UNREACHABLE: &str = "Can't be reached: is it switched on, with DLNA enabled?";
pub const JELLYFIN_UNREACHABLE: &str = "Can't be reached: is the Jellyfin server running?";
/// Also how the Network page knows to offer "Sign in again".
pub const JELLYFIN_SIGNED_OUT: &str = "Signed out: choose Sign in again";
pub const JELLYFIN_FORM_HELP: &str = "Enter the server's address and your Jellyfin user name.";
pub const SIGNING_IN: &str = "Signing in\u{2026}";

/// A Jellyfin server found on the network, not yet signed in to.
pub fn jellyfin_at(version: &str, host: &str) -> String {
    if version.is_empty() {
        format!("Jellyfin at {host} \u{00B7} sign in to add its music")
    } else {
        format!("Jellyfin {version} at {host} \u{00B7} sign in to add its music")
    }
}

pub fn sign_in_to(server: &str) -> String {
    format!("Sign in to {server} with your Jellyfin account.")
}

pub fn jellyfin_sign_in_failed(e: impl Display) -> String {
    format!("Couldn't sign in: {e}")
}

pub fn looking_for_source(label: &str) -> String {
    format!("Looking for {label}")
}

pub fn reading_source(label: &str, songs: usize) -> String {
    format!("Reading {label}: {}", plural(songs, "song"))
}

pub fn no_server_at(addr: &str, e: impl Display) -> String {
    format!("No media server found at {addr}: {e}")
}

pub fn share_unreadable(e: impl Display) -> String {
    format!("Couldn't open the share: {e}")
}

pub fn source_unreadable(e: impl Display) -> String {
    format!("Couldn't read its music: {e}")
}

/// Shown on the Network page, under the shares.
pub fn password_store_note(store: crate::credentials::Store) -> &'static str {
    match store {
        crate::credentials::Store::Keyring => "Share passwords are kept in your desktop keyring.",
        crate::credentials::Store::File => "No desktop keyring was found, so share passwords are kept in a file only you can read.",
    }
}

pub fn password_in_file_instead(share: &str, why: &str) -> String {
    format!("The password for {share} was saved in a private file instead of the keyring ({why})")
}

pub fn password_not_saved(share: &str, e: impl Display) -> String {
    format!("Couldn't save the password for {share}: {e}. You'll be asked for it again next time.")
}

pub fn connecting_to(server: &str) -> String {
    format!("Connecting to {server}\u{2026}")
}

pub fn connected_reading(name: &str) -> String {
    format!("{CONNECTED_PREFIX}{name}: reading its music now.")
}

// ---- Output and room setup -------------------------------------------------

pub const NO_DEVICES_FOUND: &str = "No devices found";
pub const NO_NETWORK_PLAYER: &str = "None (play on this computer)";
pub const SEARCHING_NETWORK: &str = "Searching the network\u{2026}";
pub const LOOKING_FOR_ROOMS: &str = "Looking for rooms\u{2026}";

pub fn contacting(addr: &str) -> String {
    format!("Contacting {addr}\u{2026}")
}

pub fn player_added(label: &str) -> String {
    format!("Added {label}. Press Apply to play through it. It will be remembered.")
}

pub fn no_player_at(addr: &str, e: impl Display) -> String {
    format!("Couldn't reach a player at {addr}: {e}")
}

pub fn rooms_unreadable(e: impl Display) -> String {
    format!("Couldn't read the rooms: {e}")
}

pub fn room_error(room: &str, e: impl Display) -> String {
    format!("{room}: {e}")
}

// ---- Views, artwork, lyrics and ReplayGain ---------------------------------

pub const PLAY_QUEUE: &str = "Play queue";

pub fn play_queue_entry(len: usize) -> String {
    format!("{PLAY_QUEUE} ({len})")
}

pub fn preset_based_on(base: &str) -> String {
    format!("Your preset, based on {base}")
}

pub fn no_artwork_online(e: impl Display) -> String {
    format!("No artwork found online: {e}")
}

pub fn lyrics_error(e: impl Display) -> String {
    format!("Lyrics: {e}")
}

pub fn replaygain_progress(title: &str, done: usize, total: usize) -> String {
    format!("ReplayGain: {title} ({done}/{total})")
}

pub fn replaygain_done(total: usize) -> String {
    format!("ReplayGain calculated for {}", plural(total, "track"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_pluralised() {
        assert_eq!(will_play_next(1), "1 track will play next");
        assert_eq!(will_play_next(3), "3 tracks will play next");
        assert_eq!(library_summary(1, 1, 0), "1 track \u{00B7} 1 folder");
        assert_eq!(library_summary(2, 3, 2), "2 tracks \u{00B7} 3 folders \u{00B7} 2 network sources");
        assert_eq!(rooms_note(1, 1), "1 of 1 room playing. Tick a room to add it; the main slider sets the whole group's volume.");
    }

    #[test]
    fn broken_playlist_message_agrees_with_its_count() {
        assert!(playlists_now_broken(1).starts_with("1 playlist now has"));
        assert!(playlists_now_broken(1).contains("Open it"));
        assert!(playlists_now_broken(2).starts_with("2 playlists now have"));
        assert!(playlists_now_broken(2).contains("Open one"));
    }

    #[test]
    fn rebuild_result_covers_every_case() {
        assert_eq!(rebuild_result(0, 0, true), "Every song in this playlist is present");
        assert_eq!(rebuild_result(0, 1, false), "Couldn't find 1 song in your library");
        assert_eq!(rebuild_result(2, 0, false), "Found all 2 moved songs; the queue is complete again");
        assert_eq!(rebuild_result(1, 4, true), "Found 1 moved song; 4 still can't be found");
    }

    #[test]
    fn transient_network_messages_are_recognised() {
        assert!(is_transient_net_status(&adding_server("Plex")));
        assert!(is_transient_net_status(&connected_reading("NAS")));
        assert!(!is_transient_net_status(&media_servers_found(2)));
    }

    #[test]
    fn copy_has_no_em_dashes() {
        // House style: no em dashes in anything the user reads.
        let samples = [QUEUE_EMPTY, ROOM_LEADS_GROUP, NO_LADSPA_PLUGINS, CUE_TAGS_READ_ONLY, &playlists_now_broken(2)];
        assert!(samples.iter().all(|s| !s.contains('\u{2014}')));
    }
}
