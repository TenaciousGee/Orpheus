// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Application controller: owns the engine, library, play queue and UI state
//! and wires Slint callbacks to them. Everything here runs on the UI thread;
//! slow work (scanning, artwork, lyrics, waveforms, ReplayGain, network
//! discovery and control) runs on worker threads that report back through
//! `Bg` messages.
//!
//! * `main_view` - the play queue and open playlist tabs (centre panel)
//! * `tree`      - the library and playlist trees, drag and drop
//! * `output`    - output routes/devices, network players, settings

mod appearance;
mod copy;
mod desktop;
mod keys;
mod main_view;
mod output;
mod plicons;
mod quick;
mod remote;
mod rooms;
mod sound;
mod sources;
mod tags;
mod tree;

use crate::audio::analysis::{Analyser, Palette};
use crate::audio::engine::{Cmd, Engine, Event, OutDevice, OutputInfo, PlayItem, Route};
use crate::audio::{replaygain, waveform};
use crate::config::NetSource;
use crate::config::{Layout, Settings};
use crate::library::{Library, PlaylistKind};
use crate::model::{khz, PlaybackMode, RepeatMode, ReplayGainMode, Track, TrackId};
use crate::online::lyrics::Lyrics;
use crate::online::upnp::TransportState;
use crate::online::upnp::{MediaServer, RemoteStatus, Renderer};
use crate::online::{artwork, lyrics};
use crate::playlist::{m3u, queue::PlayQueue};
use crate::{AppWindow, Band, LyricLine, Meter, TrackRow, TreeRow, VisualiserWindow};
use crossbeam_channel::{Receiver, Sender};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Messages from worker threads.
enum Bg {
    ScanProgress(usize, usize, String),
    ScanDone(Result<usize, String>),
    Waveform(TrackId, waveform::Waveform),
    Art(TrackId, Option<(u32, u32, Vec<u8>)>),
    Lyrics(TrackId, Option<Lyrics>),
    Renderers(Vec<Renderer>),
    PlayerAdded(String, Result<Vec<Renderer>, String>),
    Remote(u64, Result<RemoteStatus, String>),
    PlaylistIcon(i64, String, Vec<u8>),
    TagsSaved(Vec<Track>, Vec<String>),
    SonosRooms(Result<Vec<crate::online::upnp::SonosRoom>, String>),
    Toast(String),
    Progress(String, f32),
    Done(String),
    SystemDark(bool),
    /// Where share passwords are being kept (found at start-up).
    PasswordStore(crate::credentials::Store),
    /// Media servers found on the network: DLNA ones, and Jellyfin servers.
    MediaServers(Vec<crate::online::dlna::MediaServerInfo>, Vec<crate::online::jellyfin::ServerInfo>),
    /// A Jellyfin server found at a typed address: it needs a sign-in.
    JellyfinFound(crate::online::jellyfin::ServerInfo),
    /// Signing in to Jellyfin: (server, user name, access token) or why not.
    JellyfinSignedIn(Result<(crate::online::jellyfin::ServerInfo, String, String), String>),
    /// A server added by address.
    ServerProbed(Result<crate::online::dlna::MediaServerInfo, String>),
    /// A share checked before adding it: (source, password) or why not.
    ShareChecked(Result<(crate::config::NetSource, String, usize), String>),
    /// After a sync: a source's root, its song count or problem, and (for
    /// media servers) where it was found.
    SourceStatus(String, Result<usize, String>, Option<String>),
}

// Sent a few times per track, so the size of `Track` doesn't matter here.
#[allow(clippy::large_enum_variant, reason = "low-traffic channel; boxing would only add noise")]
enum RemoteCmd {
    Play(Track, Option<Track>),
    Pause,
    Resume,
    Stop,
    Seek(u64),
    Volume(f32),
    /// Ask for the player's state; carries the command generation, and whether to read the volume too.
    Poll(u64, bool),
    SetNext(Track),
}

fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}

fn rgba_image(w: u32, h: u32, data: &[u8]) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(data, w, h))
}

/// Map a dB value through piecewise breakpoints onto 0..1 (matching the scale labels).
fn scale(db: f32, points: &[f32]) -> f32 {
    if db <= points[0] {
        return 0.0;
    }
    let n = points.len() - 1;
    for i in 0..n {
        if db <= points[i + 1] {
            return (i as f32 + (db - points[i]) / (points[i + 1] - points[i])) / n as f32;
        }
    }
    1.0
}

/// Marked points on the meter faces (dB), evenly spaced on screen.
const PEAK_SCALE: &[f32] = &[-60.0, -40.0, -20.0, -10.0, -3.0, 0.0];
const VU_SCALE: &[f32] = &[-20.0, -10.0, -7.0, -5.0, -3.0, 0.0, 3.0];
/// A VU meter's 0 VU sits 18 dB below digital full scale (the EBU R68
/// alignment level), so -18 dBFS of sine reads 0 on the dial.
const VU_REFERENCE_DBFS: f32 = 18.0;
const VU_READOUT_FLOOR_DB: f32 = -60.0;
/// Peak readouts at or below this show as minus infinity.
const PEAK_READOUT_SILENT_DB: f32 = crate::audio::analysis::SILENCE_DB + 1.0;

// Main loop timing.
const MIN_FPS: u32 = 10;
const MAX_FPS: u32 = 60;
/// Longest frame step fed to the meter ballistics, so a stall (a dialog, a
/// suspended laptop) doesn't make the needles jump.
const MAX_FRAME_STEP_SECS: f32 = 0.2;
/// How often to ask a network player where it is: quickly while its
/// visuals are on screen, otherwise just often enough for the seek bar.
const REMOTE_POLL_FAST_MS: u64 = 250;
const REMOTE_POLL_SLOW_MS: u64 = 900;
/// A poll that hasn't answered after this long is abandoned and retried.
const REMOTE_POLL_STUCK_SECS: u64 = 5;
/// The analyser assumes at least this rate, so a player that reports 0
/// can't cause a division by zero.
const MIN_ANALYSER_RATE_HZ: u32 = 8_000;

/// A track counts as played (play count, last played) once it finishes, or
/// after half its length or four minutes, whichever comes first. This is
/// the rule Last.fm uses for scrobbling.
const PLAYED_AFTER_MAX_MS: u64 = 240_000;
/// "Previous" restarts the current track if it has played longer than this.
const RESTART_INSTEAD_OF_PREVIOUS_MS: u64 = 3_000;

// Sizes of images drawn in Rust (pixels, before display scaling).
const WAVEFORM_SIZE_PX: (f32, f32) = (600.0, 36.0);
const SCOPE_SIZE_PX: (usize, usize) = (480, 160);
const RADIAL_MIN_PX: usize = 48;
const RADIAL_MAX_PX: usize = 720;
const RADIAL_DEFAULT_PX: [f32; 2] = [200.0, 300.0];
const RADIAL_MIN_REPORTED_PX: f32 = 32.0;
const NOW_PLAYING_ART_PX: u32 = 900;

/// The smallest window the layout works at.
const MIN_WINDOW_WIDTH_PX: f32 = 900.0;
const MIN_WINDOW_HEIGHT_PX: f32 = 560.0;

/// Background progress updates are throttled to these intervals so the UI
/// thread isn't flooded.
const SCAN_PROGRESS_INTERVAL_MS: u64 = 120;
const SOURCE_PROGRESS_INTERVAL_MS: u64 = 200;
/// How long a toast stays up.
const TOAST_MS: u64 = 2_800;
/// Sound page changes are saved once nothing has changed for this long
/// (and only while the app is running normally, not after a stall).
const DSP_SAVE_SETTLE_SECS: u64 = 2;
const DSP_SAVE_ACTIVE_SECS: u64 = 1;
/// A network player's volume is read back this often, to pick up changes
/// made in its own app.
const REMOTE_VOLUME_POLL_SECS: u64 = 3;

/// The generation used for messages the network player's worker sends
/// without being asked (errors), so they're never mistaken for stale replies.
const REMOTE_GEN_UNSOLICITED: u64 = u64::MAX;

/// Where playback is this frame, from the engine or a network player.
struct PlaybackSnapshot {
    remote: bool,
    pos_ms: u64,
    dur_ms: u64,
    playing: bool,
    paused: bool,
}

/// A spectrum analyser set up from the user's visualiser settings.
fn analyser_for(v: &crate::config::VisualSettings) -> Analyser {
    let mut analyser = Analyser::new(v.spectrum_bands as usize);
    analyser.palette = Palette::from_name(&v.palette);
    analyser.min_db = v.spectrum_min_db;
    analyser.falloff_db_s = v.spectrum_falloff_db_per_s;
    analyser.peak_hold_s = v.peak_hold_ms as f32 / crate::util::MS_PER_SEC as f32;
    analyser
}

/// The shares that can be opened right now. Each one that can't is
/// reported to the UI; its songs stay hidden until it's back.
fn reachable_shares(shares: &[String], tx: &Sender<Bg>) -> Vec<String> {
    let mut reachable = Vec::new();
    for s in shares {
        match crate::vfs::list_dir(std::path::Path::new(s)) {
            Ok(_) => reachable.push(s.clone()),
            Err(e) => crate::util::send_or_drop(tx, Bg::SourceStatus(s.clone(), Err(e.to_string()), None)),
        }
    }
    reachable
}

/// Bring one media server's songs up to date. Returns how many were added.
/// A server that can't be found has its songs hidden until it's back.
fn sync_media_server(lib: &mut Library, source: &NetSource, tx: &Sender<Bg>) -> usize {
    use crate::online::dlna;
    let root = &source.root;
    crate::util::send_or_drop(tx, Bg::ScanProgress(0, 0, copy::looking_for_source(&source.label)));
    let Some(server) = dlna::locate(dlna::udn_of(root), &source.location) else {
        crate::util::log_failure("mark offline", dlna::mark_offline(lib, root));
        crate::util::send_or_drop(tx, Bg::SourceStatus(root.clone(), Err(copy::SERVER_UNREACHABLE.into()), None));
        return 0;
    };
    let before = lib.count_in_root(root);
    let mut last = Instant::now();
    let r = dlna::sync(lib, &server, &mut |n| {
        if last.elapsed() > Duration::from_millis(SOURCE_PROGRESS_INTERVAL_MS) {
            last = Instant::now();
            crate::util::send_or_drop(tx, Bg::ScanProgress(n, 0, copy::reading_source(&source.label, n)));
        }
    });
    let location = Some(server.location.clone());
    match r {
        Ok(n) => {
            crate::util::send_or_drop(tx, Bg::SourceStatus(root.clone(), Ok(n), location));
            lib.count_in_root(root).saturating_sub(before) as usize
        }
        Err(e) => {
            crate::util::send_or_drop(tx, Bg::SourceStatus(root.clone(), Err(copy::source_unreadable(format!("{e:#}"))), location));
            0
        }
    }
}

/// Bring one Jellyfin server's songs up to date. Returns how many were added.
/// Its songs are hidden while it can't be reached, or if its sign-in has
/// stopped working (the row on the Network page then offers to sign in again).
fn sync_jellyfin_server(lib: &mut Library, source: &NetSource, tx: &Sender<Bg>) -> usize {
    use crate::online::jellyfin;
    let root = &source.root;
    let id = jellyfin::id_of(root);
    crate::util::send_or_drop(tx, Bg::ScanProgress(0, 0, copy::looking_for_source(&source.label)));
    let Some(server) = jellyfin::locate(id, &source.location) else {
        crate::util::log_failure("mark offline", crate::online::dlna::mark_offline(lib, root));
        crate::util::send_or_drop(tx, Bg::SourceStatus(root.clone(), Err(copy::JELLYFIN_UNREACHABLE.into()), None));
        return 0;
    };
    if server.address != source.location {
        // It moved: point the sign-in at the new address.
        if let Some(token) = crate::credentials::password(root) {
            jellyfin::set_session(id, &server.address, &token);
        }
    }
    let before = lib.count_in_root(root);
    let mut last = Instant::now();
    let r = jellyfin::sync(lib, id, &mut |n| {
        if last.elapsed() > Duration::from_millis(SOURCE_PROGRESS_INTERVAL_MS) {
            last = Instant::now();
            crate::util::send_or_drop(tx, Bg::ScanProgress(n, 0, copy::reading_source(&source.label, n)));
        }
    });
    let location = Some(server.address.clone());
    match r {
        Ok(n) => {
            crate::util::send_or_drop(tx, Bg::SourceStatus(root.clone(), Ok(n), location));
            lib.count_in_root(root).saturating_sub(before) as usize
        }
        Err(e) if jellyfin::is_signed_out(&e) => {
            crate::util::log_failure("mark offline", crate::online::dlna::mark_offline(lib, root));
            crate::util::send_or_drop(tx, Bg::SourceStatus(root.clone(), Err(copy::JELLYFIN_SIGNED_OUT.into()), location));
            0
        }
        Err(e) => {
            crate::util::send_or_drop(tx, Bg::SourceStatus(root.clone(), Err(copy::source_unreadable(format!("{e:#}"))), location));
            0
        }
    }
}

fn queue_path() -> PathBuf {
    crate::config::data_dir().join(crate::config::QUEUE_FILE)
}

pub struct App {
    ui: AppWindow,
    vis_win: Option<VisualiserWindow>,
    theme: crate::themes::Resolved,
    system_dark: bool,
    wave: Option<(TrackId, waveform::Waveform)>,
    qo_candidates: Vec<crate::config::QuickOutput>,
    settings: Settings,
    lib: Library,
    engine: Engine,
    queue: PlayQueue,
    mode: PlaybackMode,

    // Centre panel: tab 0 is the queue, then open playlists.
    main_tabs: Vec<i64>,
    main_tab: usize,
    rows: Vec<Track>,
    row_model: Rc<VecModel<TrackRow>>,
    selection: HashSet<usize>,
    anchor: Option<usize>,
    view_sort: String,

    // Library tree
    lib_filter: usize,
    lib_text: String,
    lib_groups: Vec<tree::ArtistGroup>,
    lib_nodes: Vec<tree::LibNode>,
    lib_expanded: HashSet<String>,
    lib_sel: HashSet<usize>,
    lib_anchor: Option<usize>,
    lib_model: Rc<VecModel<TreeRow>>,

    // Playlists tree
    pl_nodes: Vec<tree::PlNode>,
    pl_expanded: HashSet<i64>,
    pl_sel: HashSet<usize>,
    pl_anchor: Option<usize>,
    pl_model: Rc<VecModel<TreeRow>>,
    ctx_pane: String,
    static_playlists: Vec<(i64, String)>,
    pending_new_playlist: Vec<TrackId>,

    now: Option<Track>,
    lyrics: Option<Lyrics>,
    last_lyric: Option<usize>,
    info: OutputInfo,

    analyser: Analyser,
    band_model: Rc<VecModel<Band>>,
    last_tick: Instant,
    remote_poll: Instant,
    /// Bumped by every play, seek and pause sent to a network player, so that
    /// status replies from before it are ignored.
    remote_gen: u64,
    plugin_list: Vec<crate::audio::ladspa::PluginInfo>,
    plugin_cache: Vec<crate::audio::ladspa::PluginInfo>,
    dsp_dirty: bool,
    tag_edit: Option<tags::TagEdit>,
    plugin_view: Vec<usize>,
    plugin_filter: String,
    dsp_save_at: Instant,
    mpris: Option<crate::mpris::Mpris>,
    mpris_rx: Option<Receiver<crate::mpris::Command>>,
    mpris_art: String,
    mpris_last: Instant,
    /// Size the seek-bar waveform is shown at (logical pixels).
    wave_size: (f32, f32),
    remote_sought: Option<Instant>,
    scan_quiet: bool,
    scan_before: u64,
    scan_missing_before: u64,
    /// Settings > Network: servers seen on the network, and each source's state.
    media_servers: Vec<crate::online::dlna::MediaServerInfo>,
    jellyfin_servers: Vec<crate::online::jellyfin::ServerInfo>,
    source_status: HashMap<String, Result<usize, String>>,
    net_searched: Option<Instant>,
    /// A source was added while a scan was running: scan again after it.
    sync_again: bool,
    /// Type-to-jump in the library: what's been typed, and when.
    type_buf: String,
    type_at: Instant,
    pending_jump: Option<usize>,
    last_scan: Instant,
    pl_icons: HashMap<i64, (String, slint::Image)>,
    pl_icons_pending: HashMap<i64, String>,
    poll_in_flight: bool,
    last_volume_poll: Instant,
    volume_touched: Option<Instant>,
    /// A track we just asked the local engine to play, to ignore stale start events.
    pending_play: Option<(TrackId, Instant)>,
    /// Silent local decode that drives the visuals while a network player plays.
    mirror: Option<crate::audio::mirror::Mirror>,
    remote_clock: crate::audio::mirror::RemoteClock,

    bg_tx: Sender<Bg>,
    bg_rx: Receiver<Bg>,
    busy: bool,
    toast_until: Option<Instant>,

    routes: Vec<Route>,
    route_devices: Vec<OutDevice>,
    renderers: Vec<Renderer>,
    searching_players: bool,
    remote_tx: Option<Sender<RemoteCmd>>,
    remote_name: Option<String>,
    remote_renderer: Option<Renderer>,
    rooms: Vec<crate::online::upnp::SonosRoom>,
    room_volume_gen: u64,
    rooms_model: std::cell::RefCell<Option<Rc<VecModel<crate::RoomRow>>>>,
    room_volume_latest: std::sync::Arc<std::sync::atomic::AtomicU64>,
    remote_state: RemoteStatus,
    remote_started: Option<Instant>,
}

/// Connect a Slint callback to an `App` method, e.g.
/// `on!(app, ui, on_stop, |a| a.stop())`. The closure receives the app,
/// mutably borrowed, as `a`, followed by the callback's own arguments.
macro_rules! on {
    ($app:ident, $ui:ident, $method:ident, |$a:ident $(, $arg:ident : $t:ty)*| $body:expr) => {{
        let app = $app.clone();
        $ui.$method(move |$($arg: $t),*| {
            #[allow(unused_mut)]
            let mut $a = app.borrow_mut();
            $body
        });
    }};
}

impl App {
    /// Build the app and connect it to the window. Fails only if the library
    /// database can't be opened, as nothing else works without it.
    pub fn new(ui: AppWindow) -> anyhow::Result<Rc<RefCell<App>>> {
        let settings = Settings::load();
        let lib = anyhow::Context::with_context(Library::open_default(), || {
            format!("opening the music library at {}", crate::library::db_path().display())
        })?;
        let engine = Engine::start(settings.output.clone(), settings.volume);
        let (bg_tx, bg_rx) = crossbeam_channel::unbounded();
        let analyser = analyser_for(&settings.visuals);
        let mut queue = PlayQueue::load(&queue_path());
        queue.shuffle = settings.shuffle;
        queue.repeat = settings.repeat;
        let row_model = Rc::new(VecModel::default());
        ui.set_rows(ModelRc::from(row_model.clone()));
        let lib_model = Rc::new(VecModel::default());
        ui.set_lib_tree(ModelRc::from(lib_model.clone()));
        let pl_model = Rc::new(VecModel::default());
        ui.set_pl_tree(ModelRc::from(pl_model.clone()));
        let band_model = Rc::new(VecModel::from(vec![Band { level: 0.0, peak: 0.0 }; settings.visuals.spectrum_bands as usize]));
        ui.set_bands(ModelRc::from(band_model.clone()));
        let mode = settings.playback_mode;
        let app = App {
            ui,
            vis_win: None,
            theme: crate::themes::Resolved::new(&crate::themes::THEMES[0], None),
            system_dark: true,
            wave: None,
            qo_candidates: Vec::new(),
            settings,
            lib,
            engine,
            queue,
            mode,
            main_tabs: Vec::new(),
            main_tab: 0,
            rows: Vec::new(),
            row_model,
            selection: HashSet::new(),
            anchor: None,
            view_sort: String::new(),
            lib_filter: 0,
            lib_text: String::new(),
            lib_groups: Vec::new(),
            lib_nodes: Vec::new(),
            lib_expanded: HashSet::new(),
            lib_sel: HashSet::new(),
            lib_anchor: None,
            lib_model,
            pl_nodes: Vec::new(),
            pl_expanded: HashSet::new(),
            pl_sel: HashSet::new(),
            pl_anchor: None,
            pl_model,
            ctx_pane: String::new(),
            static_playlists: Vec::new(),
            pending_new_playlist: Vec::new(),
            now: None,
            lyrics: None,
            last_lyric: None,
            info: OutputInfo::default(),
            analyser,
            band_model,
            last_tick: Instant::now(),
            remote_poll: Instant::now(),
            remote_gen: 0,
            remote_renderer: None,
            rooms: Vec::new(),
            room_volume_gen: 0,
            rooms_model: std::cell::RefCell::new(None),
            room_volume_latest: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            plugin_list: Vec::new(),
            plugin_cache: Vec::new(),
            dsp_dirty: false,
            tag_edit: None,
            plugin_view: Vec::new(),
            plugin_filter: String::new(),
            dsp_save_at: Instant::now(),
            mpris: None,
            mpris_rx: None,
            mpris_art: String::new(),
            mpris_last: Instant::now(),
            wave_size: WAVEFORM_SIZE_PX,
            remote_sought: None,
            scan_quiet: false,
            scan_before: 0,
            scan_missing_before: 0,
            media_servers: Vec::new(),
            jellyfin_servers: Vec::new(),
            source_status: HashMap::new(),
            net_searched: None,
            sync_again: false,
            type_buf: String::new(),
            type_at: Instant::now(),
            pending_jump: None,
            last_scan: Instant::now(),
            pl_icons: HashMap::new(),
            pl_icons_pending: HashMap::new(),
            poll_in_flight: false,
            last_volume_poll: Instant::now(),
            volume_touched: None,
            pending_play: None,
            mirror: None,
            remote_clock: Default::default(),
            bg_tx,
            bg_rx,
            busy: false,
            toast_until: None,
            routes: Vec::new(),
            route_devices: Vec::new(),
            renderers: Vec::new(),
            searching_players: false,
            remote_tx: None,
            remote_name: None,
            remote_state: RemoteStatus::default(),
            remote_started: None,
        };
        let app = Rc::new(RefCell::new(app));
        app.borrow_mut().restore_session();
        Self::wire(&app);
        Self::start_timer(&app);
        Ok(app)
    }

    /// Put the window back as it was last time: size, layout, theme, library
    /// views and the track that was playing (without starting it), then look
    /// for library changes and network players in the background.
    fn restore_session(&mut self) {
        self.ui.window().set_size(slint::LogicalSize::new(
            self.settings.window_width.max(MIN_WINDOW_WIDTH_PX),
            self.settings.window_height.max(MIN_WINDOW_HEIGHT_PX),
        ));
        self.ui.set_layout_presets(ModelRc::from(Rc::new(VecModel::from(Layout::PRESETS.iter().map(ss).collect::<Vec<_>>()))));
        self.push_custom_layouts();
        self.init_theme();
        self.init_mpris();
        self.ui.set_app_version(env!("CARGO_PKG_VERSION").into());
        self.ui.set_app_notice(crate::NOTICE.into());
        self.load_plugin_descriptions();
        self.apply_dsp();
        self.init_sources();
        self.apply_layout_to_ui();
        self.push_transport_flags();
        self.ui.set_volume(self.settings.volume);
        self.ui.set_ffmpeg_ok(crate::audio::decoder::ffmpeg_available());
        self.reload_library_tree();
        self.refresh_playlist_tree();
        self.refresh_main();
        self.refresh_library_text();
        self.update_volume_enabled();
        self.push_output_target();
        // Show what was playing last time (without starting playback).
        if let Some(id) = self.queue.current_id() {
            self.set_now(id);
        }
        if self.lib.count() == 0 && !self.settings.library_roots.is_empty() {
            self.rescan();
        } else {
            // Pick up anything added, changed or removed since last time.
            self.rescan_quietly();
        }
        // Look for players at start-up (always, if one was chosen last time).
        if self.settings.network_renderers || !self.settings.network_player.is_empty() {
            self.discover();
        }
    }

    // ------------------------------------------------------------------
    // Wiring

    /// Connect every UI callback to the app, grouped by area of the window.
    fn wire(app: &Rc<RefCell<App>>) {
        Self::wire_transport(app);
        Self::wire_drag_and_drop(app);
        Self::wire_trees(app);
        Self::wire_main_panel(app);
        Self::wire_now_playing(app);
        Self::wire_layout_and_appearance(app);
        Self::wire_settings(app);
        Self::wire_dialogs(app);
        Self::wire_window(app);
    }

    /// Play, pause, seek, volume, shuffle, repeat and the queue-led switch.
    fn wire_transport(app: &Rc<RefCell<App>>) {
        let ui = app.borrow().ui.clone_strong();
        on!(app, ui, on_play_pause, |a| a.play_pause());
        on!(app, ui, on_stop, |a| a.stop());
        on!(app, ui, on_next, |a| a.next(true));
        on!(app, ui, on_prev, |a| a.prev());
        on!(app, ui, on_seek, |a, f: f32| a.seek(f));
        on!(app, ui, on_set_volume, |a, v: f32| a.set_volume(v));
        on!(app, ui, on_toggle_shuffle, |a| {
            let s = !a.queue.shuffle;
            a.queue.set_shuffle(s);
            a.settings.shuffle = s;
            a.after_queue_change();
        });
        on!(app, ui, on_cycle_repeat, |a| {
            a.queue.repeat = a.queue.repeat.next();
            a.settings.repeat = a.queue.repeat;
            a.after_queue_change();
        });
        on!(app, ui, on_toggle_queue_led, |a| {
            a.mode = if a.mode == PlaybackMode::QueueLed { PlaybackMode::PlaylistLed } else { PlaybackMode::QueueLed };
            a.settings.playback_mode = a.mode;
            a.push_transport_flags();
            let message = copy::playback_mode(a.mode);
            a.toast(message);
            a.refresh_main();
        });
    }

    /// Dragging tracks between the library, playlists, tabs and the main list.
    fn wire_drag_and_drop(app: &Rc<RefCell<App>>) {
        let ui = app.borrow().ui.clone_strong();
        ui.on_make_drag(slint::DataTransfer::from);
        on!(app, ui, on_drop_on_main, |a, d: slint::DataTransfer, idx: i32| a.drop_on_main(&d, idx.max(0) as usize));
        on!(app, ui, on_drop_on_playlist, |a, d: slint::DataTransfer, row: i32| a.drop_on_playlist(&d, row as usize));
        on!(app, ui, on_drop_on_tab, |a, d: slint::DataTransfer, to: i32| a.drop_on_tab(&d, to as usize));
        on!(app, ui, on_left_layout_changed, |a| a.read_left_layout());
    }

    /// The library and playlist trees on the left.
    fn wire_trees(app: &Rc<RefCell<App>>) {
        let ui = app.borrow().ui.clone_strong();
        on!(app, ui, on_lib_filter_chosen, |a, i: i32| {
            a.lib_filter = i as usize;
            a.ui.set_lib_filter(i);
            a.reload_library_tree();
        });
        on!(app, ui, on_lib_filter_edited, |a, t: SharedString| {
            a.lib_text = t.to_string();
            a.reload_library_tree();
        });
        on!(app, ui, on_tree_click, |a, p: SharedString, i: i32, c: bool, s: bool| a.tree_click(&p, i as usize, c, s));
        on!(app, ui, on_tree_toggle, |a, p: SharedString, i: i32| a.tree_toggle(&p, i as usize));
        on!(app, ui, on_tree_activate, |a, p: SharedString, i: i32| a.tree_activate(&p, i as usize));
        on!(app, ui, on_tree_context, |a, p: SharedString, i: i32| a.tree_context(&p, i as usize));
        on!(app, ui, on_tree_action, |a, act: SharedString| a.tree_action(&act));
        on!(app, ui, on_tree_add_to_playlist, |a, pi: i32| {
            if let Some((id, name)) = a.static_playlists.get(pi as usize).cloned() {
                let ids = a.tree_selection_ids(&a.ctx_pane.clone());
                a.add_ids_to_playlist(id, &ids, &name);
            }
        });
        on!(app, ui, on_pl_button, |a, b: SharedString| match b.as_str() {
            keys::playlist_button::NEW => {
                a.pending_new_playlist.clear();
                a.prompt("new-playlist", "New playlist", "");
            }
            keys::playlist_button::AUTO => a.open_auto(-1),
            keys::playlist_button::IMPORT => a.import_playlist(),
            _ => {}
        });
    }

    /// The tabs and track list in the centre.
    fn wire_main_panel(app: &Rc<RefCell<App>>) {
        let ui = app.borrow().ui.clone_strong();
        on!(app, ui, on_main_tab_selected, |a, i: i32| a.select_main_tab(i as usize));
        on!(app, ui, on_main_tab_closed, |a, i: i32| a.close_main_tab(i as usize));
        on!(app, ui, on_row_select, |a, i: i32, c: bool, s: bool| a.select(i as usize, c, s));
        on!(app, ui, on_row_activate, |a, i: i32| a.row_activate(i as usize));
        on!(app, ui, on_row_action, |a, act: SharedString, i: i32| a.row_action(&act, i as usize));
        on!(app, ui, on_row_rate, |a, i: i32, r: i32| a.rate_rows(i as usize, r as u8));
        on!(app, ui, on_row_love, |a, i: i32| a.love_row(i as usize));
        on!(app, ui, on_row_add_to_playlist, |a, i: i32, p: i32| {
            if let Some((id, name)) = a.static_playlists.get(p as usize).cloned() {
                let ids = a.selected_ids(i as usize);
                a.add_ids_to_playlist(id, &ids, &name);
            }
        });
        on!(app, ui, on_delete_selected, |a| {
            if let Some(&i) = a.selection.iter().min() {
                a.row_action("remove", i);
            }
        });
        on!(app, ui, on_view_action, |a, act: SharedString| a.view_action(&act));
        on!(app, ui, on_sort_by, |a, k: SharedString| a.sort_view(&k));
    }

    /// The now-playing panel: rating, love, artwork and lyrics.
    fn wire_now_playing(app: &Rc<RefCell<App>>) {
        let ui = app.borrow().ui.clone_strong();
        on!(app, ui, on_now_rate, |a, r: i32| {
            if let Some(id) = a.now.as_ref().map(|t| t.id) {
                a.lib_write(copy::SAVING_RATING, |lib| lib.set_rating(id, r as u8));
                a.after_stats_change(id);
            }
        });
        on!(app, ui, on_now_love, |a| {
            if let Some(t) = a.now.clone() {
                a.lib_write(copy::SAVING_LOVED, |lib| lib.set_loved(t.id, !t.loved));
                a.after_stats_change(t.id);
            }
        });
        on!(app, ui, on_now_action, |a, act: SharedString| match act.as_str() {
            keys::now_playing::FETCH_ART => {
                if let Some(t) = a.now.clone() {
                    a.fetch_art(t, true);
                }
            }
            keys::now_playing::FETCH_LYRICS => {
                if let Some(t) = a.now.clone() {
                    a.fetch_lyrics(t, true);
                }
            }
            _ => {}
        });
    }

    /// Layouts, visualisers, themes, the sound page, tags, rooms and output buttons.
    fn wire_layout_and_appearance(app: &Rc<RefCell<App>>) {
        let ui = app.borrow().ui.clone_strong();
        on!(app, ui, on_layout_preset_chosen, |a, p: SharedString| {
            let was_detached = a.settings.layout.visuals_detached;
            a.settings.layout = match a.settings.custom_layouts.iter().find(|l| l.preset == p.as_str()) {
                // A saved layout comes back exactly as it was saved.
                Some(saved) => saved.clone(),
                None => Layout { left_tabs: a.settings.layout.left_tabs.clone(), ..Layout::preset(&p) },
            };
            let detached = a.settings.layout.visuals_detached;
            if detached != was_detached {
                a.settings.layout.visuals_detached = was_detached;
                a.set_detached(detached);
            }
            a.apply_layout_to_ui();
            a.settings.save();
        });
        on!(app, ui, on_layout_action, |a, act: SharedString, name: SharedString| a.layout_action(&act, &name));
        on!(app, ui, on_layout_changed, |a| a.read_layout_from_ui());
        // Click a synced lyric line to jump to it.
        on!(app, ui, on_lyric_seek, |a, ms: i32| {
            if a.now.is_some() {
                a.seek_ms(ms.max(0) as u64);
            }
        });
        on!(app, ui, on_toggle_visual, |a, k: SharedString| {
            let l = &mut a.settings.layout;
            match k.as_str() {
                keys::visual::SPECTRUM => l.show_spectrum = !l.show_spectrum,
                keys::visual::SPECTROGRAM => l.show_spectrogram = !l.show_spectrogram,
                keys::visual::SCOPE => l.show_scope = !l.show_scope,
                keys::visual::RADIAL => l.show_radial = !l.show_radial,
                keys::visual::NEEDLES => l.show_needles = !l.show_needles,
                _ => l.show_meters = !l.show_meters,
            }
            a.apply_layout_to_ui();
        });
        on!(app, ui, on_detach_visuals, |a| a.set_detached(true));
        on!(app, ui, on_theme_chosen, |a, i: i32| a.theme_chosen(i));
        on!(app, ui, on_accent_chosen, |a, i: i32| a.accent_chosen(i));
        on!(app, ui, on_palette_chosen, |a, i: i32| a.palette_chosen(i));
        on!(app, ui, on_colour_set, |a, i: i32, v: SharedString| a.colour_set(i, &v));
        on!(app, ui, on_colour_nudge, |a, i: i32, step: f32| a.colour_nudge(i, step));
        on!(app, ui, on_colour_reset, |a, i: i32| a.colour_reset(i));
        on!(app, ui, on_colours_reset_all, |a| a.colours_reset_all());
        on!(app, ui, on_theme_action, |a, act: SharedString| a.theme_action(&act));
        on!(app, ui, on_dsp_set, |a, k: SharedString, i: i32, v: f32| a.dsp_set(&k, i, v));
        on!(app, ui, on_dsp_scan_plugins, |a| a.dsp_scan_plugins());
        on!(app, ui, on_dsp_filter, |a, f: SharedString| a.dsp_filter(&f));
        on!(app, ui, on_tags_edited, |a, i: i32, t: SharedString| a.tags_edited(i, &t));
        on!(app, ui, on_tags_action, |a, act: SharedString| a.tags_action(&act));
        on!(app, ui, on_open_rooms, |a| a.open_rooms());
        on!(app, ui, on_room_toggle, |a, i: i32| a.room_toggle(i));
        on!(app, ui, on_room_volume, |a, i: i32, v: f32| a.room_volume(i, v));
        on!(app, ui, on_wave_resized, |a, w: f32, h: f32| {
            // Re-draw once the size has really changed (not on every pixel of a drag).
            if (w - a.wave_size.0).abs() >= 1.0 || (h - a.wave_size.1).abs() >= 1.0 {
                a.wave_size = (w, h);
                a.render_waveform();
            }
        });
        on!(app, ui, on_quick_output, |a, i: i32| a.quick_output(i));
        on!(app, ui, on_quick_choice_changed, |a, slot: i32, i: i32| a.quick_choice_changed(slot, i));
        on!(app, ui, on_refresh_quick_choices, |a| a.build_quick_choices());
        on!(app, ui, on_dock_visuals_internal, |a| a.dock_visuals());
        on!(app, ui, on_reset_clip, |a| a.analyser.clipped = [false; 2]);
        // Stored outside the app state: Slint can report the size while the
        // app is mid-update (e.g. as the visuals window opens), and borrowing
        // the app again there would panic.
        ui.on_radial_size(|s| set_radial_px(false, s));
    }

    /// The Settings window and library folders.
    fn wire_settings(app: &Rc<RefCell<App>>) {
        let ui = app.borrow().ui.clone_strong();
        on!(app, ui, on_open_settings, |a, tab: i32| a.open_settings(tab));
        on!(app, ui, on_net_action, |a, act: SharedString, root: SharedString| a.net_action(&act, &root));
        on!(app, ui, on_net_label, |a, root: SharedString, label: SharedString| a.net_label(&root, &label));
        on!(app, ui, on_net_add_address, |a, addr: SharedString| a.net_add_address(&addr));
        on!(app, ui, on_share_connect, |a| a.share_connect());
        on!(app, ui, on_jellyfin_sign_in, |a| a.jellyfin_sign_in());
        on!(app, ui, on_badges_changed, |a| a.badges_changed());
        on!(app, ui, on_jump_letter, |a, l: SharedString| a.jump_to_artist(&l, false));
        {
            // Returns whether the key was used, so other shortcuts still work.
            let app = app.clone();
            ui.on_type_jump(move |t| app.try_borrow_mut().map(|mut a| a.type_jump(&t)).unwrap_or(false));
        }
        on!(app, ui, on_apply_settings, |a| a.apply_settings());
        on!(app, ui, on_add_root, |a| {
            if let Some(dir) = rfd::FileDialog::new().set_title(copy::DIALOG_ADD_FOLDER).pick_folder() {
                if !a.settings.library_roots.contains(&dir) {
                    a.settings.library_roots.push(dir);
                }
                a.push_roots();
            }
        });
        on!(app, ui, on_remove_root, |a, i: i32| {
            if (i as usize) < a.settings.library_roots.len() {
                a.settings.library_roots.remove(i as usize);
                a.push_roots();
            }
        });
        on!(app, ui, on_rescan, |a| {
            a.settings.save();
            a.rescan();
        });
        on!(app, ui, on_route_chosen, |a, i: i32| a.route_chosen(i as usize, None));
        on!(app, ui, on_refresh_devices, |a| {
            let i = a.ui.get_route_index().max(0) as usize;
            let keep = a.route_devices.get(a.ui.get_out_device_index().max(0) as usize).map(|d| d.id.clone());
            a.route_chosen(i, keep);
        });
        on!(app, ui, on_discover_renderers, |a| a.discover());
        on!(app, ui, on_add_player, |a, s: SharedString| a.add_player(&s));
    }

    /// The auto-playlist editor, prompts and ReplayGain.
    fn wire_dialogs(app: &Rc<RefCell<App>>) {
        let ui = app.borrow().ui.clone_strong();
        on!(app, ui, on_open_auto, |a, id: i32| a.open_auto(id as i64));
        on!(app, ui, on_save_auto, |a| a.save_auto());
        {
            let app = app.clone();
            ui.on_auto_preview(move |q| {
                app.try_borrow().ok().and_then(|a| a.lib.search(&q, "", None).ok()).map(|v| v.len() as i32).unwrap_or(0)
            });
        }
        on!(app, ui, on_prompt_accepted, |a, kind: SharedString, text: SharedString| a.prompt_accepted(&kind, &text));
    }

    /// Closing the main window quits, after saving state.
    fn wire_window(app: &Rc<RefCell<App>>) {
        let ui = app.borrow().ui.clone_strong();
        let app2 = app.clone();
        ui.window().on_close_requested(move || {
            if let Ok(mut a) = app2.try_borrow_mut() {
                a.shutdown();
            }
            // Fails only if the loop has already stopped, which is the goal.
            crate::util::log_failure("quit", slint::quit_event_loop());
            slint::CloseRequestResponse::HideWindow
        });
    }

    fn start_timer(app: &Rc<RefCell<App>>) {
        let timer = slint::Timer::default();
        let app2 = app.clone();
        let fps = app.borrow().settings.visuals.fps.clamp(MIN_FPS, MAX_FPS);
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(1000 / fps as u64), move || {
            if let Ok(mut a) = app2.try_borrow_mut() {
                a.tick();
            }
        });
        std::mem::forget(timer);
    }

    // ------------------------------------------------------------------
    // Periodic work

    /// Called every frame by the UI timer.
    fn tick(&mut self) {
        self.tick_type_jump();
        self.tick_mpris();
        self.save_dsp_if_settled();
        let dt = self.last_tick.elapsed().as_secs_f32().min(MAX_FRAME_STEP_SECS);
        self.last_tick = Instant::now();
        self.rescan_if_due();
        self.drain_messages();
        let now = self.playback_snapshot();
        self.push_progress(&now);
        self.follow_lyrics(now.pos_ms);
        let visuals_visible = self.visuals_visible();
        self.poll_remote_if_due(now.playing, visuals_visible);
        if visuals_visible {
            self.tick_visuals(&now, dt);
        } else {
            self.drain_visual_tap();
            self.mirror = None;
        }
        self.expire_toast();
    }

    /// Sound page changes are saved once the sliders have been still for a
    /// moment, rather than on every step of a drag.
    fn save_dsp_if_settled(&mut self) {
        if self.dsp_dirty
            && self.last_tick.elapsed() < Duration::from_secs(DSP_SAVE_ACTIVE_SECS)
            && self.dsp_save_at.elapsed() > Duration::from_secs(DSP_SAVE_SETTLE_SECS)
        {
            self.dsp_dirty = false;
            self.dsp_save_at = Instant::now();
            self.settings.save();
        }
    }

    fn rescan_if_due(&mut self) {
        let every = self.settings.rescan_minutes;
        if every > 0 && self.last_scan.elapsed() > Duration::from_secs(u64::from(every) * crate::util::SECS_PER_MIN) {
            self.rescan_quietly();
        }
    }

    /// Handle everything the engine and worker threads have sent since the last frame.
    fn drain_messages(&mut self) {
        while let Ok(ev) = self.engine.events.try_recv() {
            self.on_engine_event(ev);
        }
        while let Ok(m) = self.bg_rx.try_recv() {
            self.on_bg(m);
        }
    }

    /// Where playback is, from the engine or the network player.
    fn playback_snapshot(&self) -> PlaybackSnapshot {
        let sh = &self.engine.shared;
        if self.remote_tx.is_some() {
            let state = self.remote_state.state;
            let dur_ms = if self.remote_state.duration_ms > 0 {
                self.remote_state.duration_ms
            } else {
                self.now.as_ref().map(|t| t.duration_ms).unwrap_or(0)
            };
            PlaybackSnapshot {
                remote: true,
                // Between polls, the clock estimates where the player has got to.
                pos_ms: self.remote_clock.estimate(Instant::now()).unwrap_or(self.remote_state.position_ms),
                dur_ms,
                playing: state.is_playing(),
                paused: state == TransportState::Paused,
            }
        } else {
            PlaybackSnapshot {
                remote: false,
                pos_ms: sh.position_ms.load(Ordering::Relaxed),
                dur_ms: sh.duration_ms.load(Ordering::Relaxed),
                playing: sh.playing.load(Ordering::Relaxed),
                paused: sh.paused.load(Ordering::Relaxed),
            }
        }
    }

    fn push_progress(&self, now: &PlaybackSnapshot) {
        if self.now.is_some() {
            self.ui.set_position_text(ss(crate::util::format_duration_ms(now.pos_ms)));
            self.ui.set_duration_text(ss(crate::util::format_duration_ms(now.dur_ms)));
            self.ui.set_progress(if now.dur_ms > 0 { (now.pos_ms as f32 / now.dur_ms as f32).min(1.0) } else { 0.0 });
        }
        self.ui.set_playing(now.playing || now.paused);
        self.ui.set_paused(now.paused);
    }

    /// Highlight the synced lyric line for the current position.
    fn follow_lyrics(&mut self, pos_ms: u64) {
        if let Some(l) = &self.lyrics {
            let line = l.current_line(pos_ms);
            if line != self.last_lyric {
                self.last_lyric = line;
                self.push_lyrics();
            }
        }
    }

    fn visuals_visible(&self) -> bool {
        self.settings.layout.show_visuals || self.vis_win.as_ref().is_some_and(|w| w.window().is_visible())
    }

    /// Ask the network player where it is. Quickly while its visuals are
    /// mirrored (so the clock catches each second ticking over), slowly
    /// otherwise, and one request at a time so replies never pile up behind
    /// a slow command.
    fn poll_remote_if_due(&mut self, playing: bool, visuals_visible: bool) {
        if self.remote_tx.is_none() {
            return;
        }
        let poll_every = if visuals_visible && playing { REMOTE_POLL_FAST_MS } else { REMOTE_POLL_SLOW_MS };
        let stuck = self.remote_poll.elapsed() > Duration::from_secs(REMOTE_POLL_STUCK_SECS);
        if (self.poll_in_flight && !stuck) || self.remote_poll.elapsed() <= Duration::from_millis(poll_every) {
            return;
        }
        self.remote_poll = Instant::now();
        // Pick up volume changes made in the player's own app now and then.
        let with_volume = self.last_volume_poll.elapsed() > Duration::from_secs(REMOTE_VOLUME_POLL_SECS);
        if with_volume {
            self.last_volume_poll = Instant::now();
        }
        if let Some(tx) = &self.remote_tx {
            if tx.send(RemoteCmd::Poll(self.remote_gen, with_volume)).is_ok() {
                self.poll_in_flight = true;
            }
        }
    }

    /// Take everything the engine's visualisation tap holds: the samples the
    /// DAC actually played since the last frame.
    fn drain_visual_tap(&self) -> Vec<f32> {
        let mut buf = Vec::new();
        if let Some(c) = self.engine.shared.vis.lock().as_mut() {
            if let Ok(chunk) = c.read_chunk(c.slots()) {
                let (a, b) = chunk.as_slices();
                buf.extend_from_slice(a);
                buf.extend_from_slice(b);
                chunk.commit_all();
            }
        }
        buf
    }

    /// Feed the analyser and redraw the meters and visualisers. Locally that
    /// is what the DAC played; for a network player, a local decode of the
    /// same track kept in step with it (the "mirror").
    fn tick_visuals(&mut self, now: &PlaybackSnapshot, dt: f32) {
        let mut buf = self.drain_visual_tap();
        if now.remote {
            buf.clear();
            self.update_mirror(now.pos_ms, &mut buf);
        } else {
            self.mirror = None;
            self.push_visual_source("", false);
        }
        self.analyser.rate = match (&self.mirror, now.remote) {
            (Some(m), true) => m.rate(),
            _ => self.engine.shared.rate.load(Ordering::Relaxed),
        }
        .max(MIN_ANALYSER_RATE_HZ);
        self.analyser.feed(&buf);
        self.analyser.tick(dt, now.paused || !now.playing);
        self.push_visuals();
    }

    fn expire_toast(&mut self) {
        if self.toast_until.is_some_and(|t| Instant::now() > t) {
            self.ui.set_toast(ss(""));
            self.toast_until = None;
        }
    }

    /// Keep the visual mirror on the network player's track and position.
    fn update_mirror(&mut self, pos: u64, buf: &mut Vec<f32>) {
        let Some(t) = self.now.clone() else {
            self.mirror = None;
            self.push_visual_source("", false);
            return;
        };
        let key = format!("{}:{}", t.id, t.path.display());
        if self.mirror.as_ref().map(|m| m.key != key).unwrap_or(true) {
            self.mirror = Some(crate::audio::mirror::Mirror::start(t.path.clone(), t.start_ms, t.end_ms, key));
        }
        let gain = self.mirror_gain(&t);
        if let Some(m) = &self.mirror {
            m.set_gain(gain);
        }
        let player = self.remote_name.clone().unwrap_or_else(|| "network player".into());
        let player = player.split_once(": ").map(|x| x.1.to_string()).unwrap_or(player);
        if let Some(m) = self.mirror.as_mut() {
            if m.failed() {
                self.push_visual_source(&format!("Visuals aren't available for this track on {player}"), true);
                return;
            }
            m.set_position(pos);
            m.drain(buf);
            self.push_visual_source(&format!("Mirrored from {player}"), false);
        }
    }

    fn push_visual_source(&self, note: &str, unavailable: bool) {
        if self.ui.get_visual_source() != note || self.ui.get_visuals_unavailable() != unavailable {
            self.ui.set_visual_source(ss(note));
            self.ui.set_visuals_unavailable(unavailable);
            if let Some(w) = &self.vis_win {
                w.set_visual_source(ss(note));
                w.set_visuals_unavailable(unavailable);
            }
        }
    }

    fn push_visuals(&mut self) {
        let n = self.analyser.bands.len();
        if self.band_model.row_count() != n {
            self.band_model.set_vec(vec![Band { level: 0.0, peak: 0.0 }; n]);
        }
        for i in 0..n {
            self.band_model.set_row_data(i, Band { level: self.analyser.band_level(i), peak: self.analyser.band_peak_level(i) });
        }
        let m = |c: usize| Meter {
            peak: scale(self.analyser.peak_db[c], PEAK_SCALE),
            hold: scale(self.analyser.peak_hold_db[c], PEAK_SCALE),
            vu: scale(self.analyser.vu_db[c] + VU_REFERENCE_DBFS, VU_SCALE),
            vu_db: (self.analyser.vu_db[c] + VU_REFERENCE_DBFS).max(VU_READOUT_FLOOR_DB),
            clip: self.analyser.clipped[c],
            peak_db: ss(if self.analyser.peak_hold_db[c] <= PEAK_READOUT_SILENT_DB {
                "-\u{221E}".to_string()
            } else {
                format!("{:+.1}", self.analyser.peak_hold_db[c])
            }),
        };
        let (ml, mr) = (m(0), m(1));
        let l = &self.settings.layout;
        let spectro = if l.show_spectrogram {
            let (w, h, px) = self.analyser.render_spectrogram();
            Some(rgba_image(w as u32, h as u32, &px))
        } else {
            None
        };
        let scope = if l.show_scope {
            Some(rgba_image(SCOPE_SIZE_PX.0 as u32, SCOPE_SIZE_PX.1 as u32, &self.analyser.render_scope(SCOPE_SIZE_PX.0, SCOPE_SIZE_PX.1)))
        } else {
            None
        };
        let radial = if l.show_radial {
            let peak = crate::themes::rgb(self.theme.get("needle"));
            // Physical pixels at the size shown (capped to keep it cheap).
            let detached = self.settings.layout.visuals_detached;
            let scale = match (detached, &self.vis_win) {
                (true, Some(w)) => w.window().scale_factor(),
                _ => self.ui.window().scale_factor(),
            };
            let size = ((radial_px(detached) * scale).round() as usize).clamp(RADIAL_MIN_PX, RADIAL_MAX_PX);
            Some(rgba_image(size as u32, size as u32, &self.analyser.render_radial(size, peak)))
        } else {
            None
        };
        let note = format!("{} kHz", khz(self.analyser.rate));
        let detached = self.settings.layout.visuals_detached;
        if !detached {
            self.ui.set_meter_l(ml.clone());
            self.ui.set_meter_r(mr.clone());
            if let Some(i) = &spectro {
                self.ui.set_spectrogram(i.clone());
            }
            if let Some(i) = &scope {
                self.ui.set_scope(i.clone());
            }
            if let Some(i) = &radial {
                self.ui.set_radial(i.clone());
            }
            self.ui.set_rate_note(ss(&note));
        }
        if let Some(w) = &self.vis_win {
            if w.window().is_visible() {
                w.set_bands(ModelRc::from(self.band_model.clone()));
                w.set_left(ml);
                w.set_right(mr);
                if let Some(i) = spectro {
                    w.set_spectrogram(i);
                }
                if let Some(i) = scope {
                    w.set_scope(i);
                }
                if let Some(i) = radial {
                    w.set_radial(i);
                }
                w.set_rate_note(ss(note));
            }
        }
    }

    fn on_engine_event(&mut self, ev: Event) {
        match ev {
            Event::TrackStarted { id, info } => {
                // A start event from just before the user picked another track: not ours to follow.
                if let Some((want, at)) = self.pending_play {
                    if id != want && at.elapsed() < Duration::from_secs(3) {
                        return;
                    }
                    self.pending_play = None;
                }
                self.queue.sync_to(id);
                self.queue.save(&queue_path());
                self.info = info;
                self.set_now(id);
                self.refresh_main_flags();
                self.queue_next_to_engine();
            }
            Event::TrackFinished { id, played_ms, completed } => {
                let dur = self.lib.get(id).map(|t| t.duration_ms).unwrap_or(0);
                if completed || played_ms >= (dur / 2).min(PLAYED_AFTER_MAX_MS) {
                    crate::util::log_failure("record play", self.lib.record_play(id));
                    self.after_stats_change(id);
                }
            }
            Event::NeedNext => self.queue_next_to_engine(),
            Event::Stopped => {
                if self.remote_tx.is_none() {
                    self.refresh_main_flags();
                    self.ui.set_progress(0.0);
                    self.ui.set_position_text(ss("0:00"));
                }
            }
            Event::Error(e) => {
                log::warn!("{e}");
                self.status(&e);
                self.toast(&e);
            }
        }
    }

    /// Handle one message from a worker thread.
    fn on_bg(&mut self, m: Bg) {
        match m {
            Bg::ScanProgress(..) if self.scan_quiet => {}
            Bg::ScanProgress(done, total, current) => self.on_scan_progress(done, total, current),
            Bg::ScanDone(r) => self.on_scan_done(r),
            Bg::Waveform(id, wf) => {
                self.wave = Some((id, wf));
                self.render_waveform();
            }
            Bg::SystemDark(d) => self.on_system_dark(d),
            Bg::PasswordStore(store) => self.ui.set_password_note(ss(copy::password_store_note(store))),
            Bg::MediaServers(v, j) => self.on_media_servers(v, j),
            Bg::JellyfinFound(s) => self.on_jellyfin_found(s),
            Bg::JellyfinSignedIn(r) => self.on_jellyfin_signed_in(r),
            Bg::ServerProbed(r) => self.on_server_probed(r),
            Bg::ShareChecked(r) => self.on_share_checked(r),
            Bg::SourceStatus(root, r, loc) => self.on_source_status(root, r, loc),
            Bg::Art(id, img) => self.on_art(id, img),
            Bg::Lyrics(id, l) => self.on_lyrics(id, l),
            Bg::Renderers(r) => self.on_renderers(r),
            Bg::PlayerAdded(addr, r) => self.on_player_added(addr, r),
            Bg::PlaylistIcon(id, sig, px) => self.on_playlist_icon(id, sig, px),
            Bg::TagsSaved(u, e) => self.on_tags_saved(u, e),
            Bg::SonosRooms(r) => self.on_sonos_rooms(r),
            Bg::Toast(m) => self.toast(&m),
            Bg::Remote(gen, r) => self.on_remote_reply(gen, r),
            Bg::Progress(text, p) => {
                self.ui.set_busy(true);
                self.ui.set_busy_progress(p);
                self.ui.set_status_text(ss(text));
            }
            Bg::Done(text) => {
                self.ui.set_busy(false);
                self.status(&text);
                self.toast(&text);
                self.refresh_main();
            }
        }
    }

    fn on_scan_progress(&mut self, done: usize, total: usize, current: String) {
        self.ui.set_busy(true);
        self.ui.set_busy_progress(if total > 0 { done as f32 / total as f32 } else { 0.0 });
        // Without a total it's a network source reporting in its own words.
        self.ui.set_status_text(ss(if total == 0 { current } else { copy::scanning(done, total, &current) }));
    }

    fn on_scan_done(&mut self, r: Result<usize, String>) {
        self.busy = false;
        self.ui.set_busy(false);
        self.last_scan = Instant::now();
        let after = self.lib.count();
        match r {
            Ok(n) if self.scan_quiet => {
                // A quiet rescan that found nothing new says nothing.
                if n == 0 && after == self.scan_before {
                    return;
                }
                self.status(&copy::library_updated(n, self.scan_before.saturating_sub(after)));
            }
            Ok(n) => self.status(&copy::scan_complete(n)),
            Err(e) => self.status(&copy::scan_failed(e)),
        }
        let broken = self.lib.playlists_with_missing();
        if broken > 0 && self.lib.missing_count() > self.scan_missing_before {
            self.toast(&copy::playlists_now_broken(broken));
        }
        self.reload_library_tree();
        self.refresh_playlist_tree();
        self.refresh_main();
        self.refresh_library_text();
        // "Adding…" and "Connected…" have done their job: the rows say how it went.
        if copy::is_transient_net_status(&self.ui.get_net_status()) {
            self.ui.set_net_status(ss(""));
        }
        self.push_net();
        if std::mem::take(&mut self.sync_again) {
            self.start_scan();
        }
    }

    /// Cover art arrived; ignored if the track has changed since it was asked for.
    fn on_art(&mut self, id: TrackId, img: Option<(u32, u32, Vec<u8>)>) {
        if self.now.as_ref().map(|t| t.id) != Some(id) {
            return;
        }
        self.publish_mpris_art(id, img.clone());
        match img {
            Some((w, h, px)) => {
                self.ui.set_art(rgba_image(w, h, &px));
                self.ui.set_has_art(true);
            }
            None => self.ui.set_has_art(false),
        }
    }

    fn on_lyrics(&mut self, id: TrackId, lyrics: Option<Lyrics>) {
        if self.now.as_ref().map(|t| t.id) == Some(id) {
            self.lyrics = lyrics;
            self.last_lyric = None;
            self.push_lyrics();
        }
    }

    /// A reply from the network player's worker. Poll replies carry the
    /// generation they were asked in, and stale ones (from before a track
    /// change or reconnect) are dropped; errors the worker reports by
    /// itself are always shown.
    fn on_remote_reply(&mut self, gen: u64, r: Result<RemoteStatus, String>) {
        if gen != REMOTE_GEN_UNSOLICITED {
            self.poll_in_flight = false;
        }
        if gen == self.remote_gen || gen == REMOTE_GEN_UNSOLICITED {
            self.on_remote_status(r);
        }
    }

    // ------------------------------------------------------------------
    // Playback

    fn play_item(&self, t: &Track) -> PlayItem {
        PlayItem {
            id: t.id,
            path: t.path.clone(),
            start_ms: t.start_ms,
            end_ms: t.end_ms,
            gain: replaygain::playback_gain(t, &self.settings.replaygain, self.album_context(t)),
        }
    }

    pub(super) fn stop(&mut self) {
        if let Some(tx) = &self.remote_tx {
            crate::util::send_or_drop(tx, RemoteCmd::Stop);
            self.remote_state.state = TransportState::Stopped;
            self.remote_started = None;
        } else {
            self.engine.send(Cmd::Stop);
        }
    }

    fn next(&mut self, user: bool) {
        match self.queue.advance(user) {
            Some(_) => self.play_current(),
            None => self.stop(),
        }
        self.after_queue_change();
    }

    fn prev(&mut self) {
        let pos =
            if self.remote_tx.is_some() { self.remote_state.position_ms } else { self.engine.shared.position_ms.load(Ordering::Relaxed) };
        if pos > RESTART_INSTEAD_OF_PREVIOUS_MS {
            self.seek_ms(0);
            return;
        }
        if self.queue.previous().is_some() {
            self.play_current();
            self.after_queue_change();
        }
    }

    fn seek(&mut self, frac: f32) {
        let dur =
            if self.remote_tx.is_some() { self.remote_state.duration_ms } else { self.engine.shared.duration_ms.load(Ordering::Relaxed) };
        let dur = if dur == 0 { self.now.as_ref().map(|t| t.duration_ms).unwrap_or(0) } else { dur };
        self.seek_ms((frac as f64 * dur as f64) as u64);
    }

    fn seek_ms(&mut self, ms: u64) {
        if let Some(tx) = &self.remote_tx {
            crate::util::send_or_drop(tx, RemoteCmd::Seek(ms));
            self.remote_bump();
            self.remote_sought = Some(Instant::now());
            self.remote_state.position_ms = ms;
            let playing = self.remote_state.state == TransportState::Playing;
            self.remote_clock.report(ms, playing, Instant::now());
        } else {
            self.engine.send(Cmd::Seek(ms));
        }
    }

    fn set_volume(&mut self, v: f32) {
        self.settings.volume = v;
        self.volume_touched = Some(Instant::now());
        let key = self.output_key();
        self.settings.output_volumes.insert(key, v);
        if self.remote_tx.is_none() {
            self.settings.local_volume = v;
        }
        if let Some(tx) = &self.remote_tx {
            crate::util::send_or_drop(tx, RemoteCmd::Volume(v));
        } else {
            // Perceptual curve: slider position cubed.
            self.engine.send(Cmd::SetVolume(v * v * v));
        }
    }

    fn update_volume_enabled(&mut self) {
        let enabled = self.remote_tx.is_some() || !self.settings.output.bit_perfect;
        self.ui.set_volume_enabled(enabled);
        if !self.settings.output.bit_perfect {
            let v = self.settings.volume;
            self.engine.send(Cmd::SetVolume(v * v * v));
        }
    }

    fn set_now(&mut self, id: TrackId) {
        let Some(t) = self.lib.get(id) else { return };
        let changed = self.now.as_ref().map(|n| n.id) != Some(id);
        self.ui.set_has_track(true);
        self.ui.set_now_title(ss(t.display_title()));
        self.ui.set_now_artist(ss(t.display_artist()));
        self.ui.set_now_album(ss(if let Some(y) = t.year { format!("{} ({y})", t.album) } else { t.album.clone() }));
        self.ui.set_now_format(ss(t.format_badge()));
        self.ui.set_now_rating(t.rating as i32);
        self.ui.set_now_loved(t.loved);
        self.ui.set_now_plays(t.play_count as i32);
        let out = if self.remote_tx.is_none() && self.info.rate == 0 {
            format!("Output: {}", self.ui.get_output_target())
        } else if self.remote_tx.is_some() {
            format!("Streaming to {}", self.remote_name.clone().unwrap_or_default())
        } else {
            let mut s = self.info.describe();
            if !self.settings.output.bit_perfect {
                match self.settings.replaygain.mode {
                    ReplayGainMode::Off => {}
                    _ => {
                        let g = replaygain::playback_gain(&t, &self.settings.replaygain, self.album_context(&t));
                        s.push_str(&format!(" \u{2022} RG {:+.1} dB", crate::audio::gain_to_db(f64::from(g))));
                    }
                }
            }
            s
        };
        self.ui.set_now_output(ss(out));
        self.ui.set_bit_perfect(self.remote_tx.is_none() && self.info.bit_perfect);
        self.ui.set_resampling(self.remote_tx.is_none() && self.info.resampling);
        if let Some(w) = &self.vis_win {
            w.set_now_playing(ss(format!("{} \u{00B7} {}", t.display_artist(), t.display_title())));
        }
        if changed {
            self.ui.set_has_waveform(false);
            self.ui.set_has_art(false);
            self.lyrics = None;
            self.last_lyric = None;
            self.push_lyrics();
            self.load_assets(&t);
            self.analyser.clipped = [false; 2];
        }
        self.now = Some(t);
    }

    fn load_assets(&self, t: &Track) {
        let tx = self.bg_tx.clone();
        let tr = t.clone();
        std::thread::spawn(move || {
            if let Ok(wf) = waveform::load_or_compute(&tr) {
                crate::util::send_or_drop(&tx, Bg::Waveform(tr.id, wf));
            }
        });
        self.fetch_art(t.clone(), false);
        self.fetch_lyrics(t.clone(), false);
    }

    fn fetch_art(&self, t: Track, force_online: bool) {
        let tx = self.bg_tx.clone();
        let online = self.settings.online_artwork || force_online;
        let to_folder = self.settings.save_artwork_to_folder;
        std::thread::spawn(move || {
            let mut bytes = if force_online { None } else { artwork::local(&t) };
            if bytes.is_none() && online {
                match artwork::download(&t, to_folder) {
                    Ok(b) => bytes = Some(b),
                    Err(e) => {
                        log::info!("artwork: {e:#}");
                        if force_online {
                            crate::util::send_or_drop(&tx, Bg::Done(copy::no_artwork_online(e)));
                        }
                    }
                }
                if bytes.is_none() {
                    bytes = artwork::local(&t);
                }
            }
            let img = bytes.and_then(|b| artwork::decode_rgba(&b, NOW_PLAYING_ART_PX));
            crate::util::send_or_drop(&tx, Bg::Art(t.id, img));
        });
    }

    fn fetch_lyrics(&self, t: Track, force_online: bool) {
        let tx = self.bg_tx.clone();
        let online = self.settings.online_lyrics || force_online;
        std::thread::spawn(move || {
            let mut l = if force_online { None } else { lyrics::local(&t) };
            if l.is_none() && online {
                match lyrics::fetch(&t) {
                    Ok(x) => l = Some(x),
                    Err(e) => {
                        if force_online {
                            crate::util::send_or_drop(&tx, Bg::Done(copy::lyrics_error(e)));
                        }
                    }
                }
            }
            crate::util::send_or_drop(&tx, Bg::Lyrics(t.id, l));
        });
    }

    fn push_lyrics(&mut self) {
        let (rows, src, idx) = match &self.lyrics {
            Some(l) => {
                let cur = self.last_lyric;
                let rows: Vec<LyricLine> = if l.synced.is_empty() {
                    l.lines()
                        .into_iter()
                        .enumerate()
                        .map(|(i, s)| LyricLine { text: ss(s), active: Some(i) == cur, ..Default::default() })
                        .collect()
                } else {
                    l.synced
                        .iter()
                        .enumerate()
                        .map(|(i, (ms, s))| LyricLine {
                            text: ss(s),
                            active: Some(i) == cur,
                            ms: (*ms).min(i32::MAX as u64) as i32,
                            timed: true,
                            time: ss(crate::util::format_duration_ms(*ms)),
                        })
                        .collect()
                };
                (rows, l.source.clone(), cur.map(|c| c as i32).unwrap_or(-1))
            }
            None => (Vec::new(), String::new(), -1),
        };
        self.ui.set_lyrics(ModelRc::from(Rc::new(VecModel::from(rows))));
        self.ui.set_lyrics_source(ss(src));
        self.ui.set_lyric_index(idx);
    }

    // ------------------------------------------------------------------
    // Views & selection

    fn prompt(&mut self, kind: &str, title: &str, text: &str) {
        self.ui.set_prompt_kind(ss(kind));
        self.ui.set_prompt_title(ss(title));
        self.ui.set_prompt_text(ss(text));
        self.ui.set_show_prompt(true);
    }

    fn prompt_accepted(&mut self, kind: &str, text: &str) {
        let name = text.trim();
        if name.is_empty() {
            return;
        }
        if kind == "save-layout" && Layout::is_builtin(name) {
            self.toast(&copy::built_in_layout(name));
            return;
        }
        if kind == "save-theme" {
            if self.save_theme_preset(name) {
                self.ui.set_show_prompt(false);
            }
            return;
        }
        self.ui.set_show_prompt(false);
        if kind == "new-playlist" {
            match self.lib.create_playlist(name, &PlaylistKind::Static) {
                Ok(id) => {
                    let ids = std::mem::take(&mut self.pending_new_playlist);
                    if !ids.is_empty() {
                        self.lib_write(copy::SAVING_PLAYLIST, |lib| lib.append_to_playlist(id, &ids));
                    }
                    self.refresh_playlist_tree();
                    self.open_playlist_tab(id);
                    self.toast(&copy::playlist_created(name, ids.len()));
                }
                Err(e) => self.toast(&copy::could_not_create_playlist(e)),
            }
        } else if kind == "save-layout" {
            self.save_layout(name);
        } else if let Some(id) = kind.strip_prefix("rename:").and_then(|s| s.parse().ok()) {
            self.lib_write(copy::SAVING_PLAYLIST_NAME, |lib| lib.rename_playlist(id, name));
            self.refresh_playlist_tree();
            self.refresh_main();
        }
    }

    fn add_ids_to_playlist(&mut self, pid: i64, ids: &[TrackId], name: &str) {
        if let Err(e) = self.lib.append_to_playlist(pid, ids) {
            self.toast(&copy::could_not_add(e));
            return;
        }
        self.toast(&copy::added_to_named_playlist(ids.len(), name));
        if self.main_tab > 0 && self.main_tabs.get(self.main_tab - 1) == Some(&pid) {
            self.refresh_main();
        }
        self.refresh_playlist_tree();
    }

    fn open_auto(&mut self, id: i64) {
        if id >= 0 {
            if let Some(p) = self.lib.playlist(id) {
                if let PlaylistKind::Auto { query, sort, limit } = p.kind {
                    self.ui.set_auto_name(ss(p.name));
                    self.ui.set_auto_query(ss(query));
                    self.ui.set_auto_sort(ss(sort));
                    self.ui.set_auto_limit(limit.unwrap_or(0) as i32);
                    self.ui.set_auto_edit_id(id as i32);
                    self.ui.set_show_auto(true);
                }
            }
            return;
        }
        self.ui.set_auto_name(ss(""));
        self.ui.set_auto_query(ss(""));
        self.ui.set_auto_sort(ss(""));
        self.ui.set_auto_limit(0);
        self.ui.set_auto_edit_id(-1);
        self.ui.set_show_auto(true);
    }

    fn save_auto(&mut self) {
        let name = self.ui.get_auto_name().to_string();
        let query = self.ui.get_auto_query().to_string();
        let sort = self.ui.get_auto_sort().to_string();
        let limit = Some(self.ui.get_auto_limit() as u32).filter(|&l| l > 0);
        let edit = self.ui.get_auto_edit_id();
        let id = if edit >= 0 {
            self.lib_write(copy::SAVING_AUTO_PLAYLIST, |lib| lib.update_autoplaylist(edit as i64, &query, &sort, limit));
            self.lib_write(copy::SAVING_PLAYLIST_NAME, |lib| lib.rename_playlist(edit as i64, &name));
            edit as i64
        } else {
            match self.lib.create_playlist(&name, &PlaylistKind::Auto { query, sort, limit }) {
                Ok(id) => id,
                Err(e) => {
                    self.toast(&copy::could_not_save(e));
                    return;
                }
            }
        };
        self.ui.set_show_auto(false);
        self.refresh_playlist_tree();
        self.open_playlist_tab(id);
    }

    fn export_playlist(&mut self, id: i64) {
        let name = self.lib.playlist(id).map(|p| p.name).unwrap_or_else(|| "playlist".into());
        let ids: Vec<TrackId> = self.lib.playlist_tracks(id).unwrap_or_default().iter().map(|t| t.id).collect();
        self.export_ids(&ids, &name);
    }

    fn export_ids(&mut self, ids: &[TrackId], name: &str) {
        let tracks = self.lib.get_many(ids);
        let safe: String = name.chars().map(|c| if c == '/' { '-' } else { c }).collect();
        let dest = rfd::FileDialog::new()
            .set_title(copy::DIALOG_EXPORT_PLAYLIST)
            .set_file_name(format!("{safe}.m3u8"))
            .add_filter(copy::FILTER_M3U8, &["m3u8"])
            .add_filter(copy::FILTER_M3U, &["m3u"])
            .save_file()
            .or_else(|| {
                // No file dialog available (e.g. no desktop portal): use ~/Music/Playlists.
                let dir = directories::UserDirs::new().and_then(|u| u.audio_dir().map(|p| p.join("Playlists")))?;
                std::fs::create_dir_all(&dir).ok()?;
                Some(dir.join(format!("{safe}.m3u8")))
            });
        if let Some(dest) = dest {
            match m3u::export(&tracks, &dest, true) {
                Ok(()) => self.toast(&copy::exported_playlist(tracks.len(), dest.display())),
                Err(e) => self.toast(&copy::export_failed(e)),
            }
        }
    }

    fn import_playlist(&mut self) {
        let Some(src) = rfd::FileDialog::new()
            .set_title(copy::DIALOG_IMPORT_PLAYLIST)
            .add_filter(copy::FILTER_PLAYLISTS, crate::playlist::m3u::PLAYLIST_EXTENSIONS)
            .pick_file()
        else {
            return;
        };
        let entries = match m3u::import(&src) {
            Ok(e) => e,
            Err(e) => {
                self.toast(&copy::import_failed(e));
                return;
            }
        };
        let mut ids = Vec::new();
        let mut missing = 0;
        for e in &entries {
            let path = std::fs::canonicalize(&e.path).unwrap_or(e.path.clone());
            let found = self.lib.find_by_path(&path, e.cue_index.unwrap_or(0)).map(|t| t.id).or_else(|| {
                if path.exists() {
                    crate::library::scan::add_single(&self.lib, &path)
                        .ok()
                        .and_then(|v| v.get(e.cue_index.unwrap_or(1).saturating_sub(1) as usize).or(v.first()).copied())
                } else {
                    None
                }
            });
            match found {
                Some(id) => ids.push(id),
                None => missing += 1,
            }
        }
        let name = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Imported".into());
        if let Ok(pid) = self.lib.create_playlist(&name, &PlaylistKind::Static) {
            self.lib_write(copy::SAVING_PLAYLIST, |lib| lib.append_to_playlist(pid, &ids));
            self.refresh_playlist_tree();
            self.open_playlist_tab(pid);
        }
        self.toast(&copy::imported_playlist(ids.len(), missing));
    }

    fn calc_replaygain(&mut self, ids: Vec<TrackId>, as_albums: bool) {
        if ids.is_empty() {
            return;
        }
        let tracks = self.lib.get_many(&ids);
        let tx = self.bg_tx.clone();
        let write = self.settings.replaygain.write_tags;
        std::thread::spawn(move || {
            let Ok(lib) = Library::open_default() else { return };
            let total = tracks.len();
            let mut done = 0usize;
            let mut groups: Vec<Vec<Track>> = Vec::new();
            if as_albums {
                let mut map: HashMap<(String, String), Vec<Track>> = HashMap::new();
                for t in tracks {
                    map.entry((t.group_artist().to_string(), t.album.clone())).or_default().push(t);
                }
                groups = map.into_values().collect();
            } else {
                for t in tracks {
                    groups.push(vec![t]);
                }
            }
            for g in groups {
                if as_albums {
                    let label = g.first().map(|t| t.album.clone()).unwrap_or_default();
                    let base = done;
                    match replaygain::scan_album(&g, |k| {
                        let _ = tx.send(Bg::Progress(copy::replaygain_progress(&label, base + k, total), (base + k) as f32 / total as f32));
                    }) {
                        Ok((scans, album)) => {
                            for s in &scans {
                                crate::util::log_failure(
                                    "save ReplayGain",
                                    lib.set_replaygain(s.id, s.gain.gain_db, s.gain.peak, Some(album.gain_db), Some(album.peak)),
                                );
                                if write {
                                    if let Some(t) = g.iter().find(|t| t.id == s.id && t.cue_index.is_none()) {
                                        if let Err(e) = replaygain::write_tags(t, s.gain, Some(album)) {
                                            log::warn!("writing tags: {e:#}");
                                        }
                                    }
                                }
                            }
                        }
                        Err(e) => log::warn!("album scan: {e:#}"),
                    }
                    done += g.len();
                } else {
                    let t = &g[0];
                    crate::util::send_or_drop(
                        &tx,
                        Bg::Progress(copy::replaygain_progress(&t.display_title(), done + 1, total), done as f32 / total as f32),
                    );
                    match replaygain::scan_track(t) {
                        Ok(s) => {
                            crate::util::log_failure("save ReplayGain", lib.set_replaygain(t.id, s.gain.gain_db, s.gain.peak, None, None));
                            if write && t.cue_index.is_none() {
                                crate::util::log_failure("write ReplayGain tags", replaygain::write_tags(t, s.gain, None));
                            }
                        }
                        Err(e) => log::warn!("scan {}: {e:#}", t.path.display()),
                    }
                    done += 1;
                }
            }
            crate::util::send_or_drop(&tx, Bg::Done(copy::replaygain_done(total)));
        });
    }

    // ------------------------------------------------------------------
    // Library scanning

    fn rescan(&mut self) {
        self.scan_quiet = false;
        self.start_scan();
    }

    /// Background rescan at start-up and on a timer: only speaks up if something changed.
    fn rescan_quietly(&mut self) {
        if self.busy || (self.settings.library_roots.is_empty() && self.settings.network_sources.is_empty()) {
            return;
        }
        self.scan_quiet = true;
        self.last_scan = Instant::now();
        self.start_scan();
    }

    /// Scan the library in the background: folders and shares first, then
    /// each media server. Progress and results come back as `Bg` messages.
    fn start_scan(&mut self) {
        if self.busy {
            return;
        }
        self.scan_before = self.lib.count();
        self.scan_missing_before = self.lib.missing_count();
        self.busy = true;
        self.ui.set_busy(!self.scan_quiet);
        // Folders and SMB shares are scanned alike; media servers are read after.
        let mut roots = self.settings.library_roots.clone();
        let sign_ins = sources::sign_in_sources(&self.settings.network_sources);
        let shares: Vec<String> = sign_ins.iter().filter(|s| s.is_share()).map(|s| s.root.clone()).collect();
        roots.extend(shares.iter().map(PathBuf::from));
        let servers: Vec<NetSource> = self.settings.network_sources.iter().filter(|s| !s.is_share()).cloned().collect();
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let r = Library::open_default().and_then(|mut lib| {
                // The sign-ins may still be loading from the keyring; this
                // waits for them (and finds them cached if they're done).
                sources::load_sign_ins(&sign_ins);
                let reachable = reachable_shares(&shares, &tx);
                let mut last = Instant::now();
                let mut added = crate::library::scan::scan(&mut lib, &roots, |p| {
                    if last.elapsed() > Duration::from_millis(SCAN_PROGRESS_INTERVAL_MS) || p.done == p.total {
                        last = Instant::now();
                        crate::util::send_or_drop(&tx, Bg::ScanProgress(p.done, p.total, p.current));
                    }
                })?;
                for s in reachable {
                    crate::util::send_or_drop(&tx, Bg::SourceStatus(s.clone(), Ok(lib.count_in_root(&s) as usize), None));
                }
                for server in &servers {
                    added += if server.is_jellyfin() {
                        sync_jellyfin_server(&mut lib, server, &tx)
                    } else {
                        sync_media_server(&mut lib, server, &tx)
                    };
                }
                Ok(added)
            });
            crate::util::send_or_drop(&tx, Bg::ScanDone(r.map_err(|e| format!("{e:#}"))));
        });
    }

    fn refresh_library_text(&mut self) {
        let n = self.lib.count();
        let roots = self.settings.library_roots.len();
        let net = self.settings.network_sources.len();
        self.ui.set_library_text(ss(copy::library_summary(n, roots, net)));
    }

    // ------------------------------------------------------------------
    // Settings & devices

    fn apply_layout_to_ui(&mut self) {
        let l = self.settings.layout.clone();
        let ui = &self.ui;
        ui.set_layout_preset(ss(&l.preset));
        ui.set_show_sidebar(l.show_sidebar);
        ui.set_show_now_playing(l.show_now_playing);
        ui.set_show_visuals(l.show_visuals);
        ui.set_visuals_detached(l.visuals_detached);
        ui.set_show_queue(l.show_queue);
        ui.set_show_lyrics(l.show_lyrics);
        ui.set_show_spectrum(l.show_spectrum);
        ui.set_show_spectrogram(l.show_spectrogram);
        ui.set_show_scope(l.show_scope);
        ui.set_show_radial(l.show_radial);
        ui.set_show_meters(l.show_meters);
        ui.set_show_needles(l.show_needles);
        ui.set_sidebar_width(l.sidebar_width);
        ui.set_right_width(l.right_width);
        ui.set_visuals_height(l.visuals_height);
        if let Some(w) = &self.vis_win {
            w.set_show_spectrum(l.show_spectrum);
            w.set_show_spectrogram(l.show_spectrogram);
            w.set_show_scope(l.show_scope);
            w.set_show_radial(l.show_radial);
            w.set_show_meters(l.show_meters);
            w.set_show_needles(l.show_needles);
        }
        self.push_left_layout();
        if l.visuals_detached {
            self.set_detached(true);
        }
    }

    fn push_custom_layouts(&self) {
        let names: Vec<SharedString> = self.settings.custom_layouts.iter().map(|l| ss(&l.preset)).collect();
        self.ui.set_layout_custom(ModelRc::from(Rc::new(VecModel::from(names))));
    }

    fn layout_action(&mut self, act: &str, name: &str) {
        match act {
            keys::layout::SAVE => {
                // Suggest the current layout's name if it's one of the user's own.
                let cur = &self.settings.layout.preset;
                let suggestion = if Layout::is_builtin(cur) { "My layout".to_string() } else { cur.clone() };
                self.prompt("save-layout", "Save the current layout", &suggestion);
            }
            keys::layout::DELETE => {
                self.settings.custom_layouts.retain(|l| l.preset != name);
                self.push_custom_layouts();
                self.settings.save();
                self.toast(&copy::layout_deleted(name));
            }
            _ => {}
        }
    }

    /// Save everything about the layout as it is now under `name`, replacing
    /// a saved layout of the same name.
    fn save_layout(&mut self, name: &str) {
        self.read_layout_from_ui();
        let name = match self.settings.custom_layouts.iter().find(|l| l.preset.eq_ignore_ascii_case(name)) {
            Some(l) => l.preset.clone(),
            None => name.to_string(),
        };
        let saved = Layout { preset: name.clone(), ..self.settings.layout.clone() };
        let replaced = match self.settings.custom_layouts.iter_mut().find(|l| l.preset == name) {
            Some(l) => {
                *l = saved.clone();
                true
            }
            None => {
                self.settings.custom_layouts.push(saved.clone());
                false
            }
        };
        self.settings.layout = saved;
        self.push_custom_layouts();
        self.apply_layout_to_ui();
        self.settings.save();
        self.toast(&copy::layout_saved(&name, replaced));
    }

    pub(super) fn read_layout_from_ui(&mut self) {
        let ui = &self.ui;
        let l = &mut self.settings.layout;
        l.show_sidebar = ui.get_show_sidebar();
        l.show_now_playing = ui.get_show_now_playing();
        l.show_lyrics = ui.get_show_lyrics();
        l.show_visuals = ui.get_show_visuals();
        l.sidebar_width = ui.get_sidebar_width();
        l.right_width = ui.get_right_width();
        l.visuals_height = ui.get_visuals_height();
    }

    fn set_detached(&mut self, detached: bool) {
        self.settings.layout.visuals_detached = detached;
        self.ui.set_visuals_detached(detached);
        if detached {
            if self.vis_win.is_none() {
                match VisualiserWindow::new() {
                    Ok(w) => {
                        let weak = self.ui.as_weak();
                        w.on_dock(move || {
                            if let Some(ui) = weak.upgrade() {
                                ui.invoke_dock_visuals_internal();
                            }
                        });
                        w.on_radial_size(|s| set_radial_px(true, s));
                        let weak = self.ui.as_weak();
                        w.on_reset_clip(move || {
                            if let Some(ui) = weak.upgrade() {
                                ui.invoke_reset_clip();
                            }
                        });
                        let weak = self.ui.as_weak();
                        w.on_toggle(move |k| {
                            if let Some(ui) = weak.upgrade() {
                                ui.invoke_toggle_visual(k);
                            }
                        });
                        let weak = self.ui.as_weak();
                        w.window().on_close_requested(move || {
                            if let Some(ui) = weak.upgrade() {
                                ui.invoke_dock_visuals_internal();
                            }
                            slint::CloseRequestResponse::HideWindow
                        });
                        w.set_bands(ModelRc::from(self.band_model.clone()));
                        self.vis_win = Some(w);
                        let t = self.theme.clone();
                        crate::themes::apply(&self.ui, self.vis_win.as_ref(), &t);
                    }
                    Err(e) => {
                        self.toast(&copy::cannot_open_visualiser(e));
                        return;
                    }
                }
            }
            if let Some(w) = &self.vis_win {
                let l = &self.settings.layout;
                w.set_show_spectrum(l.show_spectrum);
                w.set_show_spectrogram(l.show_spectrogram);
                w.set_show_scope(l.show_scope);
                w.set_show_radial(l.show_radial);
                w.set_show_meters(l.show_meters);
                w.set_show_needles(l.show_needles);
                w.set_visual_source(self.ui.get_visual_source());
                w.set_visuals_unavailable(self.ui.get_visuals_unavailable());
                if let Some(t) = &self.now {
                    w.set_now_playing(ss(format!("{} \u{00B7} {}", t.display_artist(), t.display_title())));
                }
                crate::util::log_failure("showing the visualiser window", w.show());
            }
        } else if let Some(w) = &self.vis_win {
            crate::util::log_failure("hiding the visualiser window", w.hide());
        }
    }

    // ------------------------------------------------------------------
    // Misc

    /// Apply a change to the library and tell the user if it couldn't be
    /// saved. `what` names the change for the message (a `copy::SAVING_*`).
    fn lib_write<T>(&mut self, what: &str, f: impl FnOnce(&mut Library) -> anyhow::Result<T>) -> Option<T> {
        match f(&mut self.lib) {
            Ok(v) => Some(v),
            Err(e) => {
                log::warn!("library write ({what}): {e:#}");
                self.toast(&copy::could_not_save_change(what, &e));
                None
            }
        }
    }

    fn toast(&mut self, msg: &str) {
        self.ui.set_toast(ss(msg));
        self.toast_until = Some(Instant::now() + Duration::from_millis(TOAST_MS));
    }

    fn status(&mut self, msg: &str) {
        self.ui.set_status_text(ss(msg));
    }

    pub fn dock_visuals(&mut self) {
        self.set_detached(false);
    }

    fn shutdown(&mut self) {
        self.read_layout_from_ui();
        self.settings.volume = self.ui.get_volume();
        let size = self.ui.window().size().to_logical(self.ui.window().scale_factor());
        self.settings.window_width = size.width;
        self.settings.window_height = size.height;
        self.settings.save();
        self.queue.save(&queue_path());
        self.engine.send(Cmd::Quit);
        if let Some(tx) = &self.remote_tx {
            crate::util::send_or_drop(tx, RemoteCmd::Stop);
        }
        if let Some(w) = &self.vis_win {
            crate::util::log_failure("hiding the visualiser window", w.hide());
        }
    }
}

/// The streaming server network players fetch music from. One per process,
/// started the first time a network player is used. If it can't start
/// (the port is taken, say) the error is returned and the next attempt
/// tries again.
fn shared_server(port: u16) -> anyhow::Result<std::sync::Arc<MediaServer>> {
    use std::sync::{Arc, Mutex};
    static SERVER: Mutex<Option<Arc<MediaServer>>> = Mutex::new(None);
    let mut slot = SERVER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(s) = slot.as_ref() {
        return Ok(s.clone());
    }
    let server = Arc::new(MediaServer::start(port)?);
    *slot = Some(server.clone());
    Ok(server)
}

fn sort_tracks(v: &mut [Track], key: &str) {
    let (k, desc) = match key.strip_suffix(" desc") {
        Some(k) => (k, true),
        None => (key, false),
    };
    let lc = |s: &str| s.to_lowercase();
    match k {
        keys::sort_column::TITLE => v.sort_by_key(|t| lc(&t.display_title())),
        keys::sort_column::ARTIST => v.sort_by(|a, b| {
            (lc(a.display_artist()), a.year, lc(&a.album), a.disc_no, a.track_no).cmp(&(
                lc(b.display_artist()),
                b.year,
                lc(&b.album),
                b.disc_no,
                b.track_no,
            ))
        }),
        keys::sort_column::ALBUM => v.sort_by_key(|a| (lc(&a.album), a.disc_no, a.track_no)),
        keys::sort_column::RATING => v.sort_by_key(|t| t.rating),
        keys::sort_column::DURATION => v.sort_by_key(|t| t.duration_ms),
        keys::sort_column::TRACK => v.sort_by_key(|a| (a.disc_no, a.track_no, a.cue_index)),
        _ => {}
    }
    if desc {
        v.reverse();
    }
}

thread_local! {
    /// Shown size of the radial tile in logical px: [docked, own window].
    static RADIAL_PX: std::cell::Cell<[f32; 2]> = const { std::cell::Cell::new(RADIAL_DEFAULT_PX) };
}

fn set_radial_px(window: bool, s: f32) {
    RADIAL_PX.with(|c| {
        let mut v = c.get();
        v[window as usize] = s.max(RADIAL_MIN_REPORTED_PX);
        c.set(v);
    });
}

fn radial_px(window: bool) -> f32 {
    RADIAL_PX.with(|c| c.get()[window as usize])
}
