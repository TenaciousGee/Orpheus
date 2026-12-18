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
mod desktop;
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
use crate::config::{Layout, Settings};
use crate::library::{Library, PlaylistKind};
use crate::model::{fmt_time, khz, PlaybackMode, RepeatMode, ReplayGainMode, Track, TrackId};
use crate::online::lyrics::Lyrics;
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
    /// Media servers found on the network.
    MediaServers(Vec<crate::online::dlna::MediaServerInfo>),
    /// A server added by address.
    ServerProbed(Result<crate::online::dlna::MediaServerInfo, String>),
    /// A share checked before adding it: (source, password) or why not.
    ShareChecked(Result<(crate::config::NetSource, String, usize), String>),
    /// After a sync: a source's root, its song count or problem, and (for
    /// media servers) where it was found.
    SourceStatus(String, Result<usize, String>, Option<String>),
}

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

const PEAK_SCALE: &[f32] = &[-60.0, -40.0, -20.0, -10.0, -3.0, 0.0];
const VU_SCALE: &[f32] = &[-20.0, -10.0, -7.0, -5.0, -3.0, 0.0, 3.0];

fn queue_path() -> PathBuf {
    crate::config::data_dir().join("queue.json")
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

impl App {
    pub fn new(ui: AppWindow) -> Rc<RefCell<App>> {
        let settings = Settings::load();
        let lib = Library::open_default().expect("cannot open library database");
        let engine = Engine::start(settings.output.clone(), settings.volume);
        let (bg_tx, bg_rx) = crossbeam_channel::unbounded();
        let mut analyser = Analyser::new(settings.visuals.spectrum_bands as usize);
        analyser.palette = Palette::from_name(&settings.visuals.palette);
        analyser.min_db = settings.visuals.spectrum_min_db;
        analyser.falloff_db_s = settings.visuals.spectrum_falloff_db_per_s;
        analyser.peak_hold_s = settings.visuals.peak_hold_ms as f32 / 1000.0;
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
            wave_size: (600.0, 36.0),
            remote_sought: None,
            scan_quiet: false,
            scan_before: 0,
            scan_missing_before: 0,
            media_servers: Vec::new(),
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
        {
            let mut a = app.borrow_mut();
            a.ui.window().set_size(slint::LogicalSize::new(a.settings.window_width.max(900.0), a.settings.window_height.max(560.0)));
            a.ui.set_layout_presets(ModelRc::from(Rc::new(VecModel::from(Layout::PRESETS.iter().map(ss).collect::<Vec<_>>()))));
            a.push_custom_layouts();
            a.init_theme();
            a.init_mpris();
            a.ui.set_app_version(env!("CARGO_PKG_VERSION").into());
            a.ui.set_app_notice(crate::NOTICE.into());
            a.load_plugin_descriptions();
            a.apply_dsp();
            a.init_sources();
            a.apply_layout_to_ui();
            a.push_transport_flags();
            a.ui.set_volume(a.settings.volume);
            a.ui.set_ffmpeg_ok(crate::audio::decoder::ffmpeg_available());
            a.reload_library_tree();
            a.refresh_playlist_tree();
            a.refresh_main();
            a.refresh_library_text();
            a.update_volume_enabled();
            a.push_output_target();
            // Show what was playing last time (without starting playback).
            if let Some(id) = a.queue.current_id() {
                a.set_now(id);
            }
            if a.lib.count() == 0 && !a.settings.library_roots.is_empty() {
                a.rescan();
            } else {
                // Pick up anything added, changed or removed since last time.
                a.rescan_quietly();
            }
            // Look for players at start-up (always, if one was chosen last time).
            if a.settings.network_renderers || !a.settings.network_player.is_empty() {
                a.discover();
            }
        }
        Self::wire(&app);
        Self::start_timer(&app);
        app
    }

    // ------------------------------------------------------------------
    // Wiring

    fn wire(app: &Rc<RefCell<App>>) {
        let ui = app.borrow().ui.as_weak().unwrap();
        macro_rules! on {
            ($method:ident, |$a:ident $(, $arg:ident : $t:ty)*| $body:expr) => {{
                let app = app.clone();
                ui.$method(move |$($arg: $t),*| {
                    #[allow(unused_mut)]
                    let mut $a = app.borrow_mut();
                    $body
                });
            }};
        }
        // Transport
        on!(on_play_pause, |a| a.play_pause());
        on!(on_stop, |a| a.stop());
        on!(on_next, |a| a.next(true));
        on!(on_prev, |a| a.prev());
        on!(on_seek, |a, f: f32| a.seek(f));
        on!(on_set_volume, |a, v: f32| a.set_volume(v));
        on!(on_toggle_shuffle, |a| {
            let s = !a.queue.shuffle;
            a.queue.set_shuffle(s);
            a.settings.shuffle = s;
            a.after_queue_change();
        });
        on!(on_cycle_repeat, |a| {
            a.queue.repeat = match a.queue.repeat {
                RepeatMode::Off => RepeatMode::All,
                RepeatMode::All => RepeatMode::One,
                RepeatMode::One => RepeatMode::Off,
            };
            a.settings.repeat = a.queue.repeat;
            a.after_queue_change();
        });
        on!(on_toggle_queue_led, |a| {
            a.mode = if a.mode == PlaybackMode::QueueLed { PlaybackMode::PlaylistLed } else { PlaybackMode::QueueLed };
            a.settings.playback_mode = a.mode;
            a.push_transport_flags();
            let m = if a.mode == PlaybackMode::QueueLed {
                "Queue-led: Play adds to your queue and starts it"
            } else {
                "Playlist-led: Play replaces the queue with the album or playlist"
            };
            a.toast(m);
            a.refresh_main();
        });

        // Drag and drop
        ui.on_make_drag(|s| slint::DataTransfer::from(s));
        on!(on_drop_on_main, |a, d: slint::DataTransfer, idx: i32| a.drop_on_main(&d, idx.max(0) as usize));
        on!(on_drop_on_playlist, |a, d: slint::DataTransfer, row: i32| a.drop_on_playlist(&d, row as usize));
        on!(on_drop_on_tab, |a, d: slint::DataTransfer, to: i32| a.drop_on_tab(&d, to as usize));
        on!(on_left_layout_changed, |a| a.read_left_layout());

        // Trees
        on!(on_lib_filter_chosen, |a, i: i32| {
            a.lib_filter = i as usize;
            a.ui.set_lib_filter(i);
            a.reload_library_tree();
        });
        on!(on_lib_filter_edited, |a, t: SharedString| {
            a.lib_text = t.to_string();
            a.reload_library_tree();
        });
        on!(on_tree_click, |a, p: SharedString, i: i32, c: bool, s: bool| a.tree_click(&p, i as usize, c, s));
        on!(on_tree_toggle, |a, p: SharedString, i: i32| a.tree_toggle(&p, i as usize));
        on!(on_tree_activate, |a, p: SharedString, i: i32| a.tree_activate(&p, i as usize));
        on!(on_tree_context, |a, p: SharedString, i: i32| a.tree_context(&p, i as usize));
        on!(on_tree_action, |a, act: SharedString| a.tree_action(&act));
        on!(on_tree_add_to_playlist, |a, pi: i32| {
            if let Some((id, name)) = a.static_playlists.get(pi as usize).cloned() {
                let ids = a.tree_selection_ids(&a.ctx_pane.clone());
                a.add_ids_to_playlist(id, &ids, &name);
            }
        });
        on!(on_pl_button, |a, b: SharedString| match b.as_str() {
            "new" => {
                a.pending_new_playlist.clear();
                a.prompt("new-playlist", "New playlist", "");
            }
            "auto" => a.open_auto(-1),
            "import" => a.import_playlist(),
            _ => {}
        });

        // Main panel
        on!(on_main_tab_selected, |a, i: i32| a.select_main_tab(i as usize));
        on!(on_main_tab_closed, |a, i: i32| a.close_main_tab(i as usize));
        on!(on_row_select, |a, i: i32, c: bool, s: bool| a.select(i as usize, c, s));
        on!(on_row_activate, |a, i: i32| a.row_activate(i as usize));
        on!(on_row_action, |a, act: SharedString, i: i32| a.row_action(&act, i as usize));
        on!(on_row_rate, |a, i: i32, r: i32| a.rate_rows(i as usize, r as u8));
        on!(on_row_love, |a, i: i32| a.love_row(i as usize));
        on!(on_row_add_to_playlist, |a, i: i32, p: i32| {
            if let Some((id, name)) = a.static_playlists.get(p as usize).cloned() {
                let ids = a.selected_ids(i as usize);
                a.add_ids_to_playlist(id, &ids, &name);
            }
        });
        on!(on_delete_selected, |a| {
            if let Some(&i) = a.selection.iter().min() {
                a.row_action("remove", i);
            }
        });
        on!(on_view_action, |a, act: SharedString| a.view_action(&act));
        on!(on_sort_by, |a, k: SharedString| a.sort_view(&k));

        // Now playing
        on!(on_now_rate, |a, r: i32| {
            if let Some(id) = a.now.as_ref().map(|t| t.id) {
                let _ = a.lib.set_rating(id, r as u8);
                a.after_stats_change(id);
            }
        });
        on!(on_now_love, |a| {
            if let Some(t) = a.now.clone() {
                let _ = a.lib.set_loved(t.id, !t.loved);
                a.after_stats_change(t.id);
            }
        });
        on!(on_now_action, |a, act: SharedString| match act.as_str() {
            "fetch-art" => {
                if let Some(t) = a.now.clone() {
                    a.fetch_art(t, true);
                }
            }
            "fetch-lyrics" => {
                if let Some(t) = a.now.clone() {
                    a.fetch_lyrics(t, true);
                }
            }
            _ => {}
        });

        // Layout & visuals
        on!(on_layout_preset_chosen, |a, p: SharedString| {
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
        on!(on_layout_action, |a, act: SharedString, name: SharedString| a.layout_action(&act, &name));
        on!(on_layout_changed, |a| a.read_layout_from_ui());
        // Click a synced lyric line to jump to it.
        on!(on_lyric_seek, |a, ms: i32| {
            if a.now.is_some() {
                a.seek_ms(ms.max(0) as u64);
            }
        });
        on!(on_toggle_visual, |a, k: SharedString| {
            let l = &mut a.settings.layout;
            match k.as_str() {
                "spectrum" => l.show_spectrum = !l.show_spectrum,
                "spectrogram" => l.show_spectrogram = !l.show_spectrogram,
                "scope" => l.show_scope = !l.show_scope,
                "radial" => l.show_radial = !l.show_radial,
                "needles" => l.show_needles = !l.show_needles,
                _ => l.show_meters = !l.show_meters,
            }
            a.apply_layout_to_ui();
        });
        on!(on_detach_visuals, |a| a.set_detached(true));
        on!(on_theme_chosen, |a, i: i32| a.theme_chosen(i));
        on!(on_accent_chosen, |a, i: i32| a.accent_chosen(i));
        on!(on_palette_chosen, |a, i: i32| a.palette_chosen(i));
        on!(on_colour_set, |a, i: i32, v: SharedString| a.colour_set(i, &v));
        on!(on_colour_nudge, |a, i: i32, step: f32| a.colour_nudge(i, step));
        on!(on_colour_reset, |a, i: i32| a.colour_reset(i));
        on!(on_colours_reset_all, |a| a.colours_reset_all());
        on!(on_theme_action, |a, act: SharedString| a.theme_action(&act));
        on!(on_dsp_set, |a, k: SharedString, i: i32, v: f32| a.dsp_set(&k, i, v));
        on!(on_dsp_scan_plugins, |a| a.dsp_scan_plugins());
        on!(on_dsp_filter, |a, f: SharedString| a.dsp_filter(&f));
        on!(on_tags_edited, |a, i: i32, t: SharedString| a.tags_edited(i, &t));
        on!(on_tags_action, |a, act: SharedString| a.tags_action(&act));
        on!(on_open_rooms, |a| a.open_rooms());
        on!(on_room_toggle, |a, i: i32| a.room_toggle(i));
        on!(on_room_volume, |a, i: i32, v: f32| a.room_volume(i, v));
        on!(on_wave_resized, |a, w: f32, h: f32| {
            // Re-draw once the size has really changed (not on every pixel of a drag).
            if (w - a.wave_size.0).abs() >= 1.0 || (h - a.wave_size.1).abs() >= 1.0 {
                a.wave_size = (w, h);
                a.render_waveform();
            }
        });
        on!(on_quick_output, |a, i: i32| a.quick_output(i));
        on!(on_quick_choice_changed, |a, slot: i32, i: i32| a.quick_choice_changed(slot, i));
        on!(on_refresh_quick_choices, |a| a.build_quick_choices());
        on!(on_dock_visuals_internal, |a| a.dock_visuals());
        on!(on_reset_clip, |a| a.analyser.clipped = [false; 2]);
        // Stored outside the app state: Slint can report the size while the
        // app is mid-update (e.g. as the visuals window opens), and borrowing
        // the app again there would panic.
        ui.on_radial_size(|s| set_radial_px(false, s));

        // Settings
        on!(on_open_settings, |a, tab: i32| a.open_settings(tab));
        on!(on_net_action, |a, act: SharedString, root: SharedString| a.net_action(&act, &root));
        on!(on_net_label, |a, root: SharedString, label: SharedString| a.net_label(&root, &label));
        on!(on_net_add_address, |a, addr: SharedString| a.net_add_address(&addr));
        on!(on_share_connect, |a| a.share_connect());
        on!(on_badges_changed, |a| a.badges_changed());
        on!(on_jump_letter, |a, l: SharedString| a.jump_to_artist(&l, false));
        {
            // Returns whether the key was used, so other shortcuts still work.
            let app = app.clone();
            ui.on_type_jump(move |t| app.try_borrow_mut().map(|mut a| a.type_jump(&t)).unwrap_or(false));
        }
        on!(on_apply_settings, |a| a.apply_settings());
        on!(on_add_root, |a| {
            if let Some(dir) = rfd::FileDialog::new().set_title("Add music folder").pick_folder() {
                if !a.settings.library_roots.contains(&dir) {
                    a.settings.library_roots.push(dir);
                }
                a.push_roots();
            }
        });
        on!(on_remove_root, |a, i: i32| {
            if (i as usize) < a.settings.library_roots.len() {
                a.settings.library_roots.remove(i as usize);
                a.push_roots();
            }
        });
        on!(on_rescan, |a| {
            a.settings.save();
            a.rescan();
        });
        on!(on_route_chosen, |a, i: i32| a.route_chosen(i as usize, None));
        on!(on_refresh_devices, |a| {
            let i = a.ui.get_route_index().max(0) as usize;
            let keep = a.route_devices.get(a.ui.get_out_device_index().max(0) as usize).map(|d| d.id.clone());
            a.route_chosen(i, keep);
        });
        on!(on_discover_renderers, |a| a.discover());
        on!(on_add_player, |a, s: SharedString| a.add_player(&s));

        // Dialogs
        on!(on_open_auto, |a, id: i32| a.open_auto(id as i64));
        on!(on_save_auto, |a| a.save_auto());
        {
            let app = app.clone();
            ui.on_auto_preview(move |q| {
                app.try_borrow().ok().and_then(|a| a.lib.search(&q, "", None).ok()).map(|v| v.len() as i32).unwrap_or(0)
            });
        }
        on!(on_prompt_accepted, |a, kind: SharedString, text: SharedString| a.prompt_accepted(&kind, &text));
        on!(on_calc_replaygain, |a, k: SharedString| {
            let ids: Vec<TrackId> = a.rows.iter().map(|t| t.id).collect();
            a.calc_replaygain(ids, k.as_str() == "album");
        });

        let app2 = app.clone();
        ui.window().on_close_requested(move || {
            if let Ok(mut a) = app2.try_borrow_mut() {
                a.shutdown();
            }
            let _ = slint::quit_event_loop();
            slint::CloseRequestResponse::HideWindow
        });
    }

    fn start_timer(app: &Rc<RefCell<App>>) {
        let timer = slint::Timer::default();
        let app2 = app.clone();
        let fps = app.borrow().settings.visuals.fps.clamp(10, 60);
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(1000 / fps as u64), move || {
            if let Ok(mut a) = app2.try_borrow_mut() {
                a.tick();
            }
        });
        std::mem::forget(timer);
    }

    // ------------------------------------------------------------------
    // Periodic work

    fn tick(&mut self) {
        self.tick_type_jump();
        self.tick_mpris();
        if self.dsp_dirty && self.last_tick.elapsed() < Duration::from_secs(1) && self.dsp_save_at.elapsed() > Duration::from_secs(2) {
            self.dsp_dirty = false;
            self.dsp_save_at = Instant::now();
            self.settings.save();
        }
        let dt = self.last_tick.elapsed().as_secs_f32().min(0.2);
        self.last_tick = Instant::now();
        let every = self.settings.rescan_minutes;
        if every > 0 && self.last_scan.elapsed() > Duration::from_secs(every as u64 * 60) {
            self.rescan_quietly();
        }

        while let Ok(ev) = self.engine.events.try_recv() {
            self.on_engine_event(ev);
        }
        while let Ok(m) = self.bg_rx.try_recv() {
            self.on_bg(m);
        }

        let sh = self.engine.shared.clone();
        let remote = self.remote_tx.is_some();
        let remote_pos = self.remote_clock.estimate(Instant::now()).unwrap_or(self.remote_state.position_ms);
        let (pos, dur) = if remote {
            (
                remote_pos,
                if self.remote_state.duration_ms > 0 {
                    self.remote_state.duration_ms
                } else {
                    self.now.as_ref().map(|t| t.duration_ms).unwrap_or(0)
                },
            )
        } else {
            (sh.position_ms.load(Ordering::Relaxed), sh.duration_ms.load(Ordering::Relaxed))
        };
        if self.now.is_some() {
            self.ui.set_position_text(ss(fmt_time(pos)));
            self.ui.set_duration_text(ss(fmt_time(dur)));
            self.ui.set_progress(if dur > 0 { (pos as f32 / dur as f32).min(1.0) } else { 0.0 });
        }
        let playing = if remote {
            self.remote_state.state == "PLAYING" || self.remote_state.state == "TRANSITIONING"
        } else {
            sh.playing.load(Ordering::Relaxed)
        };
        let paused = if remote { self.remote_state.state == "PAUSED_PLAYBACK" } else { sh.paused.load(Ordering::Relaxed) };
        self.ui.set_playing(playing || paused);
        self.ui.set_paused(paused);

        if let Some(l) = &self.lyrics {
            let li = l.current_line(pos);
            if li != self.last_lyric {
                self.last_lyric = li;
                self.push_lyrics();
            }
        }

        let vis_visible = self.settings.layout.show_visuals || self.vis_win.as_ref().map(|w| w.window().is_visible()).unwrap_or(false);
        // Poll quickly while visuals are mirrored, so the clock catches each second ticking over.
        let poll_every = if remote && vis_visible && playing { 250 } else { 900 };
        // One poll at a time, so replies never pile up behind a slow command.
        let stuck = self.remote_poll.elapsed() > Duration::from_secs(5);
        if remote && (!self.poll_in_flight || stuck) && self.remote_poll.elapsed() > Duration::from_millis(poll_every) {
            self.remote_poll = Instant::now();
            // Pick up volume changes made in the Sonos app every few seconds.
            let with_volume = self.last_volume_poll.elapsed() > Duration::from_secs(3);
            if with_volume {
                self.last_volume_poll = Instant::now();
            }
            if let Some(tx) = &self.remote_tx {
                if tx.send(RemoteCmd::Poll(self.remote_gen, with_volume)).is_ok() {
                    self.poll_in_flight = true;
                }
            }
        }

        // Visuals: feed what the DAC actually played.
        let mut buf = Vec::new();
        if let Some(c) = sh.vis.lock().as_mut() {
            let n = c.slots();
            if let Ok(chunk) = c.read_chunk(n) {
                let (a, b) = chunk.as_slices();
                buf.extend_from_slice(a);
                buf.extend_from_slice(b);
                chunk.commit_all();
            }
        }
        if !vis_visible {
            self.mirror = None;
            return;
        }
        if remote {
            buf.clear();
            self.update_mirror(remote_pos, &mut buf);
        } else {
            self.mirror = None;
            self.push_visual_source("", false);
        }
        self.analyser.rate = match (&self.mirror, remote) {
            (Some(m), true) => m.rate(),
            _ => sh.rate.load(Ordering::Relaxed),
        }
        .max(8000);
        self.analyser.feed(&buf);
        self.analyser.tick(dt, paused || !playing);
        self.push_visuals();

        if let Some(t) = self.toast_until {
            if Instant::now() > t {
                self.ui.set_toast(ss(""));
                self.toast_until = None;
            }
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
            vu: scale(self.analyser.vu_db[c] + 18.0, VU_SCALE),
            vu_db: (self.analyser.vu_db[c] + 18.0).max(-60.0),
            clip: self.analyser.clipped[c],
            peak_db: ss(if self.analyser.peak_hold_db[c] <= -119.0 {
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
        let scope = if l.show_scope { Some(rgba_image(480, 160, &self.analyser.render_scope(480, 160))) } else { None };
        let radial = if l.show_radial {
            let peak = crate::themes::rgb(self.theme.get("needle"));
            // Physical pixels at the size shown (capped to keep it cheap).
            let detached = self.settings.layout.visuals_detached;
            let scale = match (detached, &self.vis_win) {
                (true, Some(w)) => w.window().scale_factor(),
                _ => self.ui.window().scale_factor(),
            };
            let size = ((radial_px(detached) * scale).round() as usize).clamp(48, 720);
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
                if completed || played_ms >= (dur / 2).min(240_000) {
                    let _ = self.lib.record_play(id);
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

    fn on_bg(&mut self, m: Bg) {
        match m {
            Bg::ScanProgress(_, _, _) if self.scan_quiet => {}
            Bg::ScanProgress(d, t, cur) => {
                self.ui.set_busy(true);
                self.ui.set_busy_progress(if t > 0 { d as f32 / t as f32 } else { 0.0 });
                // Without a total it's a network source reporting in its own words.
                self.ui.set_status_text(ss(if t == 0 {
                    cur
                } else {
                    format!("Scanning {d}/{t}  {}", cur.rsplit('/').next().unwrap_or(""))
                }));
            }
            Bg::ScanDone(r) => {
                self.busy = false;
                self.ui.set_busy(false);
                self.last_scan = Instant::now();
                let after = self.lib.count();
                match r {
                    Ok(n) if self.scan_quiet => {
                        if n == 0 && after == self.scan_before {
                            return;
                        }
                        let gone = self.scan_before.saturating_sub(after);
                        let mut msg = format!("Library updated: {n} new or changed");
                        if gone > 0 {
                            msg.push_str(&format!(", {gone} no longer found"));
                        }
                        self.status(&msg);
                    }
                    Ok(n) => self.status(&format!("Library scan complete: {n} new or updated tracks")),
                    Err(e) => self.status(&format!("Scan failed: {e}")),
                }
                let broken = self.lib.playlists_with_missing();
                if broken > 0 && self.lib.missing_count() > self.scan_missing_before {
                    self.toast(&format!(
                        "{broken} playlist{} now {} songs that can't be found. Open {} and choose Rebuild from library.",
                        if broken == 1 { "" } else { "s" },
                        if broken == 1 { "has" } else { "have" },
                        if broken == 1 { "it" } else { "one" }
                    ));
                }
                self.reload_library_tree();
                self.refresh_playlist_tree();
                self.refresh_main();
                self.refresh_library_text();
                // "Adding…" / "Connected…" have done their job: the rows say how it went.
                let ns = self.ui.get_net_status();
                if ns.starts_with("Adding ") || ns.starts_with("Connected to ") {
                    self.ui.set_net_status(ss(""));
                }
                self.push_net();
                if std::mem::take(&mut self.sync_again) {
                    self.start_scan();
                }
            }
            Bg::Waveform(id, wf) => {
                self.wave = Some((id, wf));
                self.render_waveform();
            }
            Bg::SystemDark(d) => self.on_system_dark(d),
            Bg::MediaServers(v) => self.on_media_servers(v),
            Bg::ServerProbed(r) => self.on_server_probed(r),
            Bg::ShareChecked(r) => self.on_share_checked(r),
            Bg::SourceStatus(root, r, loc) => self.on_source_status(root, r, loc),
            Bg::Art(id, img) => {
                if self.now.as_ref().map(|t| t.id) == Some(id) {
                    self.publish_mpris_art(id, img.clone());
                    match img {
                        Some((w, h, px)) => {
                            self.ui.set_art(rgba_image(w, h, &px));
                            self.ui.set_has_art(true);
                        }
                        None => self.ui.set_has_art(false),
                    }
                }
            }
            Bg::Lyrics(id, l) => {
                if self.now.as_ref().map(|t| t.id) == Some(id) {
                    self.lyrics = l;
                    self.last_lyric = None;
                    self.push_lyrics();
                }
            }
            Bg::Renderers(r) => self.on_renderers(r),
            Bg::PlayerAdded(addr, r) => self.on_player_added(addr, r),
            Bg::PlaylistIcon(id, sig, px) => self.on_playlist_icon(id, sig, px),
            Bg::TagsSaved(u, e) => self.on_tags_saved(u, e),
            Bg::SonosRooms(r) => self.on_sonos_rooms(r),
            Bg::Toast(m) => self.toast(&m),
            Bg::Remote(gen, r) => {
                if gen != u64::MAX {
                    self.poll_in_flight = false;
                }
                if gen == self.remote_gen || gen == u64::MAX {
                    self.on_remote_status(r);
                }
            }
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
            let _ = tx.send(RemoteCmd::Stop);
            self.remote_state.state = "STOPPED".into();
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
        if pos > 3000 {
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
            let _ = tx.send(RemoteCmd::Seek(ms));
            self.remote_bump();
            self.remote_sought = Some(Instant::now());
            self.remote_state.position_ms = ms;
            let playing = self.remote_state.state == "PLAYING";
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
            let _ = tx.send(RemoteCmd::Volume(v));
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
                        s.push_str(&format!(" \u{2022} RG {:+.1} dB", 20.0 * g.log10()));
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
                let _ = tx.send(Bg::Waveform(tr.id, wf));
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
                            let _ = tx.send(Bg::Done(format!("No artwork found online: {e}")));
                        }
                    }
                }
                if bytes.is_none() {
                    bytes = artwork::local(&t);
                }
            }
            let img = bytes.and_then(|b| artwork::decode_rgba(&b, 900));
            let _ = tx.send(Bg::Art(t.id, img));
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
                            let _ = tx.send(Bg::Done(format!("Lyrics: {e}")));
                        }
                    }
                }
            }
            let _ = tx.send(Bg::Lyrics(t.id, l));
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
                            time: ss(&format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)),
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
            self.toast(&format!("\u{201C}{name}\u{201D} is a built-in layout. Please choose another name."));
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
                        let _ = self.lib.append_to_playlist(id, &ids);
                    }
                    self.refresh_playlist_tree();
                    self.open_playlist_tab(id);
                    self.toast(&format!("Created \u{201C}{name}\u{201D} with {} tracks", ids.len()));
                }
                Err(e) => self.toast(&format!("Could not create playlist: {e}")),
            }
        } else if kind == "save-layout" {
            self.save_layout(name);
        } else if let Some(id) = kind.strip_prefix("rename:").and_then(|s| s.parse().ok()) {
            let _ = self.lib.rename_playlist(id, name);
            self.refresh_playlist_tree();
            self.refresh_main();
        }
    }

    fn add_ids_to_playlist(&mut self, pid: i64, ids: &[TrackId], name: &str) {
        if let Err(e) = self.lib.append_to_playlist(pid, ids) {
            self.toast(&format!("Could not add: {e}"));
            return;
        }
        self.toast(&format!("Added {} track(s) to \u{201C}{name}\u{201D}", ids.len()));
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
            let _ = self.lib.update_autoplaylist(edit as i64, &query, &sort, limit);
            let _ = self.lib.rename_playlist(edit as i64, &name);
            edit as i64
        } else {
            match self.lib.create_playlist(&name, &PlaylistKind::Auto { query, sort, limit }) {
                Ok(id) => id,
                Err(e) => {
                    self.toast(&format!("Could not save: {e}"));
                    return;
                }
            }
        };
        self.ui.set_show_auto(false);
        let _ = name;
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
            .set_title("Export playlist")
            .set_file_name(format!("{safe}.m3u8"))
            .add_filter("M3U8 playlist (UTF-8)", &["m3u8"])
            .add_filter("M3U playlist", &["m3u"])
            .save_file()
            .or_else(|| {
                // No file dialog available (e.g. no desktop portal): use ~/Music/Playlists.
                let dir = directories::UserDirs::new().and_then(|u| u.audio_dir().map(|p| p.join("Playlists")))?;
                std::fs::create_dir_all(&dir).ok()?;
                Some(dir.join(format!("{safe}.m3u8")))
            });
        if let Some(dest) = dest {
            match m3u::export(&tracks, &dest, true) {
                Ok(()) => self.toast(&format!("Exported {} tracks to {}", tracks.len(), dest.display())),
                Err(e) => self.toast(&format!("Export failed: {e}")),
            }
        }
    }

    fn import_playlist(&mut self) {
        let Some(src) = rfd::FileDialog::new().set_title("Import playlist").add_filter("Playlists", &["m3u", "m3u8"]).pick_file() else {
            return;
        };
        let entries = match m3u::import(&src) {
            Ok(e) => e,
            Err(e) => {
                self.toast(&format!("Import failed: {e}"));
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
            let _ = self.lib.append_to_playlist(pid, &ids);
            self.refresh_playlist_tree();
            self.open_playlist_tab(pid);
        }
        let msg = if missing > 0 {
            format!("Imported {} tracks ({missing} not found)", ids.len())
        } else {
            format!("Imported {} tracks", ids.len())
        };
        self.toast(&msg);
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
                        let _ =
                            tx.send(Bg::Progress(format!("ReplayGain: {label} ({}/{total})", base + k), (base + k) as f32 / total as f32));
                    }) {
                        Ok((scans, album)) => {
                            for s in &scans {
                                let _ = lib.set_replaygain(s.id, s.gain.gain_db, s.gain.peak, Some(album.gain_db), Some(album.peak));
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
                    let _ = tx.send(Bg::Progress(
                        format!("ReplayGain: {} ({}/{total})", t.display_title(), done + 1),
                        done as f32 / total as f32,
                    ));
                    match replaygain::scan_track(t) {
                        Ok(s) => {
                            let _ = lib.set_replaygain(t.id, s.gain.gain_db, s.gain.peak, None, None);
                            if write && t.cue_index.is_none() {
                                let _ = replaygain::write_tags(t, s.gain, None);
                            }
                        }
                        Err(e) => log::warn!("scan {}: {e:#}", t.path.display()),
                    }
                    done += 1;
                }
            }
            let _ = tx.send(Bg::Done(format!("ReplayGain calculated for {total} track(s)")));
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
        let shares: Vec<String> = self.settings.network_sources.iter().filter(|s| s.is_share()).map(|s| s.root.clone()).collect();
        roots.extend(shares.iter().map(PathBuf::from));
        let servers: Vec<(String, String, String)> = self
            .settings
            .network_sources
            .iter()
            .filter(|s| !s.is_share())
            .map(|s| (s.root.clone(), s.location.clone(), s.label.clone()))
            .collect();
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let r = Library::open_default().and_then(|mut lib| {
                // A share that can't be opened is reported (its songs hide until it's back).
                let mut reachable = Vec::new();
                for s in &shares {
                    match crate::vfs::list_dir(std::path::Path::new(s)) {
                        Ok(_) => reachable.push(s.clone()),
                        Err(e) => {
                            let _ = tx.send(Bg::SourceStatus(s.clone(), Err(e.to_string()), None));
                        }
                    }
                }
                let mut last = Instant::now();
                let mut added = crate::library::scan::scan(&mut lib, &roots, |p| {
                    if last.elapsed() > Duration::from_millis(120) || p.done == p.total {
                        last = Instant::now();
                        let _ = tx.send(Bg::ScanProgress(p.done, p.total, p.current));
                    }
                })?;
                for s in reachable {
                    let _ = tx.send(Bg::SourceStatus(s.clone(), Ok(lib.count_in_root(&s) as usize), None));
                }
                for (root, location, label) in servers {
                    let _ = tx.send(Bg::ScanProgress(0, 0, format!("Looking for {label}")));
                    let udn = root.trim_start_matches("dlna://").to_string();
                    let Some(server) = crate::online::dlna::locate(&udn, &location) else {
                        crate::online::dlna::mark_offline(&lib, &root);
                        let _ =
                            tx.send(Bg::SourceStatus(root, Err("Can't be reached: is it switched on, with DLNA enabled?".into()), None));
                        continue;
                    };
                    let before = lib.count_in_root(&root);
                    let r = crate::online::dlna::sync(&mut lib, &server, &mut |n| {
                        if last.elapsed() > Duration::from_millis(200) {
                            last = Instant::now();
                            let _ = tx.send(Bg::ScanProgress(n, 0, format!("Reading {label}: {n} songs")));
                        }
                    });
                    match r {
                        Ok(n) => {
                            added += lib.count_in_root(&root).saturating_sub(before) as usize;
                            let _ = tx.send(Bg::SourceStatus(root, Ok(n), Some(server.location.clone())));
                        }
                        Err(e) => {
                            let _ = tx.send(Bg::SourceStatus(
                                root,
                                Err(format!("Couldn't read its music: {e:#}")),
                                Some(server.location.clone()),
                            ));
                        }
                    }
                }
                Ok(added)
            });
            let _ = tx.send(Bg::ScanDone(r.map_err(|e| format!("{e:#}"))));
        });
    }

    fn refresh_library_text(&mut self) {
        let n = self.lib.count();
        let roots = self.settings.library_roots.len();
        let net = self.settings.network_sources.len();
        let mut text = format!("{n} tracks \u{00B7} {roots} folder{}", if roots == 1 { "" } else { "s" });
        if net > 0 {
            text.push_str(&format!(" \u{00B7} {net} network source{}", if net == 1 { "" } else { "s" }));
        }
        self.ui.set_library_text(ss(text));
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
            "save" => {
                // Suggest the current layout's name if it's one of the user's own.
                let cur = &self.settings.layout.preset;
                let suggestion = if Layout::is_builtin(cur) { "My layout".to_string() } else { cur.clone() };
                self.prompt("save-layout", "Save the current layout", &suggestion);
            }
            "delete" => {
                self.settings.custom_layouts.retain(|l| l.preset != name);
                self.push_custom_layouts();
                self.settings.save();
                self.toast(&format!("Deleted the \u{201C}{name}\u{201D} layout"));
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
        self.toast(&if replaced {
            format!("Updated the \u{201C}{name}\u{201D} layout")
        } else {
            format!("Saved the \u{201C}{name}\u{201D} layout")
        });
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
                        self.toast(&format!("Cannot open visualiser window: {e}"));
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
                let _ = w.show();
            }
        } else if let Some(w) = &self.vis_win {
            let _ = w.hide();
        }
    }

    // ------------------------------------------------------------------
    // Misc

    fn toast(&mut self, msg: &str) {
        self.ui.set_toast(ss(msg));
        self.toast_until = Some(Instant::now() + Duration::from_millis(2800));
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
            let _ = tx.send(RemoteCmd::Stop);
        }
        if let Some(w) = &self.vis_win {
            let _ = w.hide();
        }
    }
}

/// One streaming server per process, shared with the remote-control worker.
struct MediaServerHandle(std::sync::Arc<MediaServer>);
impl MediaServerHandle {
    fn new(port: u16) -> MediaServerHandle {
        MediaServerHandle(shared_server(port))
    }
    fn get(&self) -> &MediaServer {
        &self.0
    }
}

fn shared_server(port: u16) -> std::sync::Arc<MediaServer> {
    use std::sync::OnceLock;
    static SERVER: OnceLock<std::sync::Arc<MediaServer>> = OnceLock::new();
    SERVER.get_or_init(|| std::sync::Arc::new(MediaServer::start(port).expect("streaming server"))).clone()
}

fn sort_tracks(v: &mut [Track], key: &str) {
    let (k, desc) = match key.strip_suffix(" desc") {
        Some(k) => (k, true),
        None => (key, false),
    };
    let lc = |s: &str| s.to_lowercase();
    match k {
        "title" => v.sort_by_key(|t| lc(&t.display_title())),
        "artist" => v.sort_by(|a, b| {
            (lc(a.display_artist()), a.year, lc(&a.album), a.disc_no, a.track_no).cmp(&(
                lc(b.display_artist()),
                b.year,
                lc(&b.album),
                b.disc_no,
                b.track_no,
            ))
        }),
        "album" => v.sort_by(|a, b| (lc(&a.album), a.disc_no, a.track_no).cmp(&(lc(&b.album), b.disc_no, b.track_no))),
        "rating" => v.sort_by_key(|t| t.rating),
        "duration" => v.sort_by_key(|t| t.duration_ms),
        "track" => v.sort_by(|a, b| (a.disc_no, a.track_no, a.cue_index).cmp(&(b.disc_no, b.track_no, b.cue_index))),
        _ => {}
    }
    if desc {
        v.reverse();
    }
}

thread_local! {
    /// Shown size of the radial tile in logical px: [docked, own window].
    static RADIAL_PX: std::cell::Cell<[f32; 2]> = const { std::cell::Cell::new([200.0, 300.0]) };
}

fn set_radial_px(window: bool, s: f32) {
    RADIAL_PX.with(|c| {
        let mut v = c.get();
        v[window as usize] = s.max(32.0);
        c.set(v);
    });
}

fn radial_px(window: bool) -> f32 {
    RADIAL_PX.with(|c| c.get()[window as usize])
}
