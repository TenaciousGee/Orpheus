// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Persistent settings (`~/.config/orpheus/settings.toml`).

use crate::model::{PlaybackMode, RepeatMode, ReplayGainMode};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputSettings {
    /// How audio reaches the device: "direct", "pipewire", "pulse" or "default".
    pub route: String,
    /// Device on that route (ALSA `CARD=..,DEV=..`, PipeWire node or Pulse sink name).
    pub device: String,
    /// Human-readable name of `device`, for display.
    pub device_label: String,
    /// Open the device at the source rate/format and bypass all DSP.
    pub bit_perfect: bool,
    /// When the device cannot run at the source rate, resample instead of failing.
    pub allow_resample: bool,
    pub buffer_ms: u32,
    /// Apply TPDF dither when reducing to 16-bit output with DSP active.
    pub dither: bool,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            route: "default".into(),
            device: String::new(),
            device_label: String::new(),
            bit_perfect: false,
            allow_resample: true,
            buffer_ms: 500,
            dither: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplayGainSettings {
    pub mode: ReplayGainMode,
    pub preamp_db: f32,
    /// Gain applied to files without ReplayGain info.
    pub fallback_db: f32,
    pub prevent_clipping: bool,
    /// Write calculated values into file tags (never for CUE tracks).
    pub write_tags: bool,
}

impl Default for ReplayGainSettings {
    fn default() -> Self {
        Self { mode: ReplayGainMode::Auto, preamp_db: 0.0, fallback_db: 0.0, prevent_clipping: true, write_tags: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Layout {
    pub preset: String,
    pub show_sidebar: bool,
    pub show_now_playing: bool,
    pub show_visuals: bool,
    /// Visuals in their own window rather than docked.
    pub visuals_detached: bool,
    pub show_queue: bool,
    pub show_lyrics: bool,
    pub sidebar_width: f32,
    pub right_width: f32,
    pub visuals_height: f32,
    pub show_spectrum: bool,
    pub show_spectrogram: bool,
    pub show_scope: bool,
    pub show_meters: bool,
    /// Vintage needle VU meters.
    pub show_needles: bool,
    /// Radial (circular) spectrum.
    pub show_radial: bool,
    /// Left-pane tab order, active tab and split view.
    pub left_tabs: Vec<String>,
    pub left_tab: usize,
    pub left_split: bool,
    pub left_split_ratio: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Layout::preset(Layout::DEFAULT_PRESET)
    }
}

impl Layout {
    pub const DEFAULT_PRESET: &'static str = "Orpheus Default";
    pub const PRESETS: &'static [&'static str] = &[Self::DEFAULT_PRESET, "Now Playing", "Visualiser", "Compact", "Studio"];

    /// Whether `name` belongs to a built-in preset (and so can't be used for a saved layout).
    pub fn is_builtin(name: &str) -> bool {
        let n = name.trim();
        Self::PRESETS.iter().any(|p| p.eq_ignore_ascii_case(n)) || n.eq_ignore_ascii_case("Library")
    }

    /// One of the built-in layouts by name; unknown names give the default.
    pub fn preset(name: &str) -> Layout {
        let base = Layout {
            preset: name.to_string(),
            show_sidebar: true,
            show_now_playing: true,
            show_visuals: true,
            visuals_detached: false,
            show_queue: false,
            show_lyrics: true,
            sidebar_width: 290.0,
            right_width: 320.0,
            visuals_height: 170.0,
            show_spectrum: true,
            show_spectrogram: false,
            show_scope: false,
            show_meters: true,
            show_needles: false,
            show_radial: false,
            left_tabs: vec!["Library".into(), "Playlists".into()],
            left_tab: 0,
            left_split: false,
            left_split_ratio: 0.6,
        };
        match name {
            // The default: level meters with the vintage needle VU meters beside them.
            Self::DEFAULT_PRESET | "Library" => {
                Layout { preset: Self::DEFAULT_PRESET.to_string(), show_spectrum: false, show_needles: true, visuals_height: 210.0, ..base }
            }
            "Now Playing" => Layout { show_sidebar: false, right_width: 460.0, show_queue: true, visuals_height: 140.0, ..base },
            "Visualiser" => Layout {
                show_sidebar: false,
                show_lyrics: false,
                visuals_height: 420.0,
                show_spectrogram: true,
                show_scope: true,
                show_needles: true,
                show_radial: true,
                ..base
            },
            "Compact" => Layout { show_now_playing: false, show_visuals: false, sidebar_width: 220.0, ..base },
            "Studio" => Layout { show_queue: true, show_spectrogram: true, show_scope: true, visuals_height: 220.0, ..base },
            _ => base,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VisualSettings {
    pub spectrum_bands: u32,
    pub spectrum_min_db: f32,
    pub spectrum_falloff_db_per_s: f32,
    pub peak_hold_ms: u32,
    /// "gold", "ice", "fire", "mono"
    pub palette: String,
    pub fps: u32,
}

impl Default for VisualSettings {
    fn default() -> Self {
        Self {
            spectrum_bands: 48,
            spectrum_min_db: -90.0,
            spectrum_falloff_db_per_s: 60.0,
            peak_hold_ms: 1200,
            palette: "theme".into(),
            fps: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub library_roots: Vec<PathBuf>,
    pub output: OutputSettings,
    pub replaygain: ReplayGainSettings,
    pub layout: Layout,
    pub visuals: VisualSettings,
    pub playback_mode: PlaybackMode,
    /// In queue-led mode, carry on with the playlist once the queue empties.
    pub continue_after_queue: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub volume: f32,
    pub online_artwork: bool,
    pub save_artwork_to_folder: bool,
    pub online_lyrics: bool,
    pub network_renderers: bool,
    pub stream_port: u16,
    /// Network player to play through (its label), reconnected at start-up.
    pub network_player: String,
    /// Network players added by address (when discovery can't see them).
    pub extra_players: Vec<String>,
    pub window_width: f32,
    pub window_height: f32,
    /// Colour theme key (see `themes::THEMES`), or "system".
    pub theme: String,
    /// Accent colour name from `themes::ACCENTS`; empty for the theme's own accent.
    pub accent: String,
    /// Equaliser, crossfeed, balance, width and plugins.
    pub dsp: crate::audio::dsp::DspSettings,
    /// Theme presets the user has saved or imported.
    pub custom_themes: Vec<CustomTheme>,
    /// Layouts the user has saved, each named by its `preset` field.
    pub custom_layouts: Vec<Layout>,
    /// Media servers and network shares in the library.
    pub network_sources: Vec<NetSource>,
    /// Show where network music lives: beside albums in the library pane,
    /// and beside the album in the play queue and playlists.
    pub badges_library: bool,
    pub badges_queue: bool,
    /// Look for new, changed and removed files this often (minutes; 0 = only at start-up).
    pub rescan_minutes: u32,
    /// The user's own colours, by theme token (e.g. "centre-bg" = "#202024").
    /// Cleared whenever a theme is chosen.
    pub colours: std::collections::BTreeMap<String, String>,
    /// The three output selector buttons at the top right.
    pub quick_outputs: Vec<QuickOutput>,
    /// Volume last used on each output ("local:route:device" or "net:Room").
    pub output_volumes: std::collections::BTreeMap<String, f32>,
    /// Volume of the most recent local output; also sets the level of the
    /// meters while a network player is in use.
    pub local_volume: f32,
}

/// A theme the user saved: a built-in theme as the base, plus their accent
/// and colour changes. Also the format of exported `.orpheus-theme` files.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CustomTheme {
    pub name: String,
    /// Built-in theme key it starts from ("sx838", "dark", "system"...).
    pub base: String,
    /// Accent colour name, empty for the base theme's own.
    pub accent: String,
    /// Colour changes by token, as hex.
    pub colours: std::collections::BTreeMap<String, String>,
    /// Visualiser palette ("theme", "gold"...); empty to leave as it is.
    pub palette: String,
}

/// A library source on the network: a DLNA/UPnP media server (root
/// `dlna://<uuid>`) or an SMB share (root `smb://server/share/folder`).
/// Passwords are kept apart, in a file only the user can read.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NetSource {
    pub root: String,
    /// Shown beside its albums, e.g. "Plex".
    pub label: String,
    /// Full name, e.g. "Plex Media Server: Den".
    pub name: String,
    /// Media servers: last known description URL.
    pub location: String,
    /// Shares: sign-in.
    pub user: String,
    pub workgroup: String,
}

impl NetSource {
    /// An SMB share (as opposed to a media server).
    pub fn is_share(&self) -> bool {
        self.root.starts_with("smb://")
    }
}

fn credentials_path() -> PathBuf {
    dirs().config_dir().join(CREDENTIALS_FILE)
}

/// The saved password for a network share.
pub fn password(root: &str) -> String {
    std::fs::read_to_string(credentials_path())
        .ok()
        .and_then(|t| toml::from_str::<std::collections::BTreeMap<String, String>>(&t).ok())
        .and_then(|m| m.get(root).cloned())
        .unwrap_or_default()
}

/// Save (or, with an empty password, forget) a share's password. The file is
/// readable by the user only.
pub fn set_password(root: &str, pw: &str) {
    let p = credentials_path();
    let mut m: std::collections::BTreeMap<String, String> =
        std::fs::read_to_string(&p).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default();
    if pw.is_empty() {
        m.remove(root);
    } else {
        m.insert(root.to_string(), pw.to_string());
    }
    if let Some(d) = p.parent() {
        ensure_dir(d);
    }
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let text = toml::to_string(&m).unwrap_or_default();
    let r = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(OWNER_ONLY_MODE)
        .open(&p)
        .and_then(|mut f| f.write_all(text.as_bytes()));
    if let Err(e) = r {
        log::warn!("saving share password: {e}");
    }
    // Tighten a file created before this existed.
    use std::os::unix::fs::PermissionsExt;
    if let Err(e) = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(OWNER_ONLY_MODE)) {
        log::warn!("restricting {}: {e}", p.display());
    }
}

/// What an output selector button plays through. Stored in settings as
/// "local", "network" or "" (the names earlier versions wrote).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum QuickKind {
    #[default]
    #[serde(rename = "")]
    Unused,
    Local,
    Network,
}

/// How many output selector buttons the top bar has.
pub const QUICK_OUTPUT_SLOTS: usize = 3;

/// One output selector button: a local device on a route, or a network player.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct QuickOutput {
    pub label: String,
    pub kind: QuickKind,
    pub route: String,
    pub device: String,
    pub device_label: String,
    pub bit_perfect: bool,
    /// Network player label, e.g. "Sonos: Living Room".
    pub player: String,
}

impl QuickOutput {
    pub fn is_set(&self) -> bool {
        self.kind != QuickKind::Unused
    }
}

impl Default for Settings {
    fn default() -> Self {
        let music = directories::UserDirs::new().and_then(|u| u.audio_dir().map(|p| p.to_path_buf()));
        Self {
            library_roots: music.into_iter().collect(),
            output: Default::default(),
            replaygain: Default::default(),
            layout: Default::default(),
            visuals: Default::default(),
            playback_mode: PlaybackMode::PlaylistLed,
            continue_after_queue: true,
            shuffle: false,
            repeat: RepeatMode::Off,
            volume: 1.0,
            online_artwork: true,
            save_artwork_to_folder: false,
            online_lyrics: true,
            network_renderers: true,
            stream_port: 47_100,
            network_player: String::new(),
            extra_players: Vec::new(),
            window_width: 1480.0,
            window_height: 900.0,
            theme: "orpheus".into(),
            accent: String::new(),
            quick_outputs: vec![QuickOutput::default(); QUICK_OUTPUT_SLOTS],
            output_volumes: Default::default(),
            colours: Default::default(),
            rescan_minutes: 15,
            custom_themes: Vec::new(),
            custom_layouts: Vec::new(),
            network_sources: Vec::new(),
            badges_library: true,
            badges_queue: true,
            dsp: Default::default(),
            local_volume: 0.7,
        }
    }
}

// ----------------------------------------------------------------------------
// Where Orpheus keeps things. XDG folders: ~/.config/orpheus,
// ~/.local/share/orpheus and ~/.cache/orpheus (or the Flatpak's own).

/// Settings, in the config folder.
pub const SETTINGS_FILE: &str = "settings.toml";
/// Network share passwords, in the config folder, readable by the user only.
pub const CREDENTIALS_FILE: &str = "credentials.toml";
/// The music library, in the data folder.
/// Unix permissions for files holding passwords: readable by the owner only.
const OWNER_ONLY_MODE: u32 = 0o600;

/// Limits applied to values typed into Settings (the sliders and spin
/// boxes in ui/settings.slint use the same ranges).
pub const BUFFER_MS_RANGE: (i32, i32) = (100, 4_000);
pub const SPECTRUM_BANDS_RANGE: (i32, i32) = (12, 128);
pub const RESCAN_MINUTES_RANGE: (i32, i32) = (0, 24 * 60);

pub const LIBRARY_DB_FILE: &str = "library.db";
/// The play queue between sessions, in the data folder.
pub const QUEUE_FILE: &str = "queue.json";

/// What the cache folder holds, each in its own subfolder. Everything here
/// can be deleted; it's rebuilt when needed.
#[derive(Debug, Clone, Copy)]
pub enum Cache {
    /// Album covers downloaded or fetched from media servers.
    Artwork,
    /// Lyrics fetched from LRCLIB.
    Lyrics,
    /// Seek-bar waveform overviews.
    Waveforms,
    /// Cover images handed to the desktop's media controls.
    MediaControlArt,
}

impl Cache {
    fn folder(self) -> &'static str {
        match self {
            Cache::Artwork => "art",
            Cache::Lyrics => "lyrics",
            Cache::Waveforms => "waveforms",
            Cache::MediaControlArt => "mpris",
        }
    }
}

/// The standard folders. Without a home directory Orpheus can't keep a
/// library or settings at all, so this is a hard error at start-up.
pub fn dirs() -> directories::ProjectDirs {
    directories::ProjectDirs::from("org", "Orpheus", "orpheus").expect("Orpheus needs a home directory (HOME is not set)")
}

/// Create a folder if needed. Failures are logged: whatever then tries to
/// write there reports its own, more specific error.
pub fn ensure_dir(d: &Path) {
    if let Err(e) = std::fs::create_dir_all(d) {
        log::warn!("can't create {}: {e}", d.display());
    }
}

/// ~/.config/orpheus/settings.toml (or the XDG equivalent).
pub fn config_path() -> PathBuf {
    dirs().config_dir().join(SETTINGS_FILE)
}

/// ~/.local/share/orpheus, created if needed: the library and queue.
pub fn data_dir() -> PathBuf {
    let d = dirs().data_dir().to_path_buf();
    ensure_dir(&d);
    d
}

/// ~/.cache/orpheus, created if needed: artwork, lyrics and waveforms.
pub fn cache_dir() -> PathBuf {
    let d = dirs().cache_dir().to_path_buf();
    ensure_dir(&d);
    d
}

/// A cache entry's path: `<cache>/<kind>/<hash of key>.<ext>`. The folder is
/// created, so the caller can write straight away.
pub fn cache_file(kind: Cache, key: impl std::hash::Hash, ext: &str) -> PathBuf {
    cache_folder(kind).join(crate::util::hashed_file_name(key, ext))
}

/// One kind of cache's folder, created if needed.
pub fn cache_folder(kind: Cache) -> PathBuf {
    let dir = cache_dir().join(kind.folder());
    ensure_dir(&dir);
    dir
}

impl Settings {
    /// Load the settings, upgrading ones saved by earlier versions. A file
    /// that can't be read or parsed is logged and defaults are used (the
    /// file is left alone until the next save).
    pub fn load() -> Settings {
        let text = crate::util::read_optional(&config_path());
        let mut s: Settings =
            text.as_deref().and_then(|t| toml::from_str(t).map_err(|e| log::warn!("settings: {e}")).ok()).unwrap_or_default();
        // Settings from before themes existed: let the visualisers follow the theme.
        if text.as_deref().is_some_and(|t| !t.contains("theme =")) && s.visuals.palette == "gold" {
            s.visuals.palette = "theme".into();
        }
        if text.as_deref().is_some_and(|t| !t.contains("local_volume =")) {
            s.local_volume = s.volume;
        }
        // The "Library" preset was renamed.
        if s.layout.preset == "Library" {
            s.layout.preset = Layout::DEFAULT_PRESET.to_string();
        }
        s.quick_outputs.resize(QUICK_OUTPUT_SLOTS, QuickOutput::default());
        s
    }

    /// Save the settings. A failure is logged; the app carries on with them in memory.
    pub fn save(&self) {
        let p = config_path();
        if let Some(d) = p.parent() {
            ensure_dir(d);
        }
        match toml::to_string_pretty(self) {
            Ok(s) => {
                if let Err(e) = std::fs::write(&p, s) {
                    log::warn!("saving settings: {e}");
                }
            }
            Err(e) => log::warn!("serialising settings: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_output_kinds_read_settings_from_earlier_versions() {
        // Earlier versions stored the kind as a plain string.
        for (text, kind) in [("local", QuickKind::Local), ("network", QuickKind::Network), ("", QuickKind::Unused)] {
            let q: QuickOutput = toml::from_str(&format!("kind = \"{text}\"\nlabel = \"x\"")).expect("valid quick output");
            assert_eq!(q.kind, kind);
            assert!(toml::to_string(&q).expect("serialises").contains(&format!("kind = \"{text}\"")));
        }
        assert!(!QuickOutput::default().is_set());
    }

    #[test]
    fn default_settings_round_trip() {
        let s = Settings::default();
        let text = toml::to_string_pretty(&s).expect("serialises");
        let back: Settings = toml::from_str(&text).expect("parses");
        assert_eq!(back.quick_outputs.len(), QUICK_OUTPUT_SLOTS);
        assert_eq!(back.output.buffer_ms, s.output.buffer_ms);
    }
}
