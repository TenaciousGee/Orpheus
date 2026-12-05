// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Persistent settings (`~/.config/orpheus/settings.toml`).

use crate::model::{PlaybackMode, RepeatMode, ReplayGainMode};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
    pub fn is_share(&self) -> bool {
        self.root.starts_with("smb://")
    }
}

fn credentials_path() -> PathBuf {
    dirs().config_dir().join("credentials.toml")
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
        let _ = std::fs::create_dir_all(d);
    }
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let text = toml::to_string(&m).unwrap_or_default();
    let r = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&p)
        .and_then(|mut f| f.write_all(text.as_bytes()));
    if let Err(e) = r {
        log::warn!("saving share password: {e}");
    }
    // Tighten a file created before this existed.
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
}

/// One output selector button: a local device on a route, or a network player.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct QuickOutput {
    pub label: String,
    /// "local", "network", or empty when the slot is unused.
    pub kind: String,
    pub route: String,
    pub device: String,
    pub device_label: String,
    pub bit_perfect: bool,
    /// Network player label, e.g. "Sonos: Living Room".
    pub player: String,
}

impl QuickOutput {
    pub fn is_set(&self) -> bool {
        !self.kind.is_empty()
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
            quick_outputs: vec![QuickOutput::default(); 3],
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

pub fn dirs() -> directories::ProjectDirs {
    directories::ProjectDirs::from("org", "Orpheus", "orpheus").expect("no home directory")
}

pub fn config_path() -> PathBuf {
    dirs().config_dir().join("settings.toml")
}

pub fn data_dir() -> PathBuf {
    let d = dirs().data_dir().to_path_buf();
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn cache_dir() -> PathBuf {
    let d = dirs().cache_dir().to_path_buf();
    let _ = std::fs::create_dir_all(&d);
    d
}

impl Settings {
    pub fn load() -> Settings {
        let text = std::fs::read_to_string(config_path()).ok();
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
        s.quick_outputs.resize(3, QuickOutput::default());
        s
    }

    pub fn save(&self) {
        let p = config_path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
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
