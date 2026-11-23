//! Output selection (route + device), network players and the settings dialog.

use super::*;
use crate::audio::engine::{available_routes, list_devices_for};
use crate::online::upnp::{self, RendererSession};

fn route_help(r: Route) -> &'static str {
    match r {
        Route::Direct => "Orpheus talks to the DAC directly at each file's own sample rate and bit depth. Nothing else can play sound through this device while Orpheus is using it. Best choice for a USB DAC.",
        Route::PipeWire => "Plays through PipeWire to the chosen device, alongside other applications. PipeWire may resample to its own clock rate unless it is configured to follow the source.",
        Route::Pulse => "Plays through PulseAudio to the chosen device, alongside other applications. PulseAudio mixes and resamples, so this is not bit-perfect.",
        Route::Default => "Plays wherever your desktop sends sound (the device chosen in your system sound settings).",
    }
}

impl App {
    // ------------------------------------------------------------------
    // Settings dialog

    pub(super) fn open_settings(&mut self, tab: i32) {
        let s = &self.settings;
        self.ui.set_set_bit_perfect(s.output.bit_perfect);
        self.ui.set_set_allow_resample(s.output.allow_resample);
        self.ui.set_set_buffer_ms(s.output.buffer_ms as i32);
        self.ui.set_set_dither(s.output.dither);
        self.ui.set_set_rg_mode(match s.replaygain.mode {
            ReplayGainMode::Off => 0,
            ReplayGainMode::Track => 1,
            ReplayGainMode::Album => 2,
            ReplayGainMode::Auto => 3,
        });
        self.ui.set_set_rg_preamp(s.replaygain.preamp_db);
        self.ui.set_set_rg_fallback(s.replaygain.fallback_db);
        self.ui.set_set_rg_clip(s.replaygain.prevent_clipping);
        self.ui.set_set_rg_write(s.replaygain.write_tags);
        self.ui.set_set_online_art(s.online_artwork);
        self.ui.set_set_art_to_folder(s.save_artwork_to_folder);
        self.ui.set_set_online_lyrics(s.online_lyrics);
        self.ui.set_set_renderers(s.network_renderers);
        self.ui.set_set_bands(s.visuals.spectrum_bands as i32);
        self.ui.set_set_rescan_minutes(s.rescan_minutes as i32);

        self.routes = available_routes();
        let current = Route::from_key(&self.settings.output.route);
        let ri = self.routes.iter().position(|r| *r == current).unwrap_or(0);
        let labels: Vec<SharedString> = self.routes.iter().map(|r| ss(r.label())).collect();
        self.ui.set_routes(ModelRc::from(Rc::new(VecModel::from(labels))));
        self.ui.set_route_index(ri as i32);
        let keep = Some(self.settings.output.device.clone());
        self.route_chosen(ri, keep);
        self.push_players();
        self.push_roots();
        self.build_quick_choices();
        self.ui.set_settings_tab(tab);
        self.ui.set_show_settings(true);
    }

    /// Fill the device list for a route. `keep` selects that device id if present.
    pub(super) fn route_chosen(&mut self, i: usize, keep: Option<String>) {
        let Some(&route) = self.routes.get(i) else { return };
        let mut devs = list_devices_for(route);
        if matches!(route, Route::PipeWire | Route::Pulse) {
            devs.insert(
                0,
                OutDevice {
                    id: String::new(),
                    name: "Desktop default device".into(),
                    detail: "Follows the default output chosen in your sound settings".into(),
                },
            );
        }
        if route == Route::Default {
            devs.push(OutDevice { id: String::new(), name: "Desktop default device".into(), detail: "ALSA \"default\"".into() });
        }
        let idx = keep.and_then(|k| devs.iter().position(|d| d.id == k)).unwrap_or(0);
        let names: Vec<SharedString> = devs.iter().map(|d| ss(&d.name)).collect();
        let details: Vec<SharedString> = devs.iter().map(|d| ss(&d.detail)).collect();
        if devs.is_empty() {
            self.ui.set_out_devices(ModelRc::from(Rc::new(VecModel::from(vec![ss("No devices found")]))));
        } else {
            self.ui.set_out_devices(ModelRc::from(Rc::new(VecModel::from(names))));
        }
        self.ui.set_out_device_details(ModelRc::from(Rc::new(VecModel::from(details))));
        self.ui.set_out_device_index(idx as i32);
        self.ui.set_route_help(ss(route_help(route)));
        self.route_devices = devs;
    }

    pub(super) fn push_roots(&mut self) {
        let v: Vec<SharedString> = self.settings.library_roots.iter().map(|p| ss(p.display().to_string())).collect();
        self.ui.set_roots(ModelRc::from(Rc::new(VecModel::from(v))));
    }

    pub(super) fn push_output_target(&mut self) {
        let t = match &self.remote_name {
            Some(n) => n.clone(),
            None => {
                let r = Route::from_key(&self.settings.output.route);
                let d = &self.settings.output.device_label;
                if d.is_empty() {
                    r.short().to_string()
                } else {
                    format!("{d} \u{00B7} {}", r.short())
                }
            }
        };
        self.ui.set_output_target(ss(t));
        self.push_quick_outputs();
        self.push_dsp_ui();
    }

    pub(super) fn push_players(&mut self) {
        let mut v = vec![ss("None (play on this computer)")];
        v.extend(self.renderers.iter().map(|r| ss(r.label())));
        let idx = self.remote_name.as_ref().and_then(|n| self.renderers.iter().position(|r| &r.label() == n)).map(|i| i + 1).unwrap_or(0);
        self.ui.set_players(ModelRc::from(Rc::new(VecModel::from(v))));
        self.ui.set_player_index(idx as i32);
        self.ui.set_searching_players(self.searching_players);
    }

    pub(super) fn apply_settings(&mut self) {
        let ui = &self.ui;
        let mut out = self.settings.output.clone();
        out.bit_perfect = ui.get_set_bit_perfect();
        out.allow_resample = ui.get_set_allow_resample();
        out.buffer_ms = ui.get_set_buffer_ms().clamp(100, 4000) as u32;
        out.dither = ui.get_set_dither();
        if let Some(route) = self.routes.get(ui.get_route_index().max(0) as usize) {
            out.route = route.key().to_string();
            match self.route_devices.get(ui.get_out_device_index().max(0) as usize) {
                Some(d) => {
                    out.device = d.id.clone();
                    out.device_label = if d.id.is_empty() { String::new() } else { d.name.clone() };
                }
                None => {
                    out.device.clear();
                    out.device_label.clear();
                }
            }
        }
        let pi = ui.get_player_index();
        let want_remote = if pi > 0 { self.renderers.get(pi as usize - 1).cloned() } else { None };

        let rg = &mut self.settings.replaygain;
        rg.mode = match ui.get_set_rg_mode() {
            0 => ReplayGainMode::Off,
            1 => ReplayGainMode::Track,
            2 => ReplayGainMode::Album,
            _ => ReplayGainMode::Auto,
        };
        rg.preamp_db = ui.get_set_rg_preamp();
        rg.fallback_db = ui.get_set_rg_fallback();
        rg.prevent_clipping = ui.get_set_rg_clip();
        rg.write_tags = ui.get_set_rg_write();
        self.settings.online_artwork = ui.get_set_online_art();
        self.settings.save_artwork_to_folder = ui.get_set_art_to_folder();
        self.settings.online_lyrics = ui.get_set_online_lyrics();
        self.settings.network_renderers = ui.get_set_renderers();
        self.settings.visuals.spectrum_bands = ui.get_set_bands().clamp(12, 128) as u32;
        self.settings.rescan_minutes = ui.get_set_rescan_minutes().clamp(0, 1440) as u32;
        self.analyser.set_bands(self.settings.visuals.spectrum_bands as usize);

        self.read_quick_settings();
        let o = &self.settings.output;
        let output_changed = out.route != o.route
            || out.device != o.device
            || out.bit_perfect != o.bit_perfect
            || out.allow_resample != o.allow_resample
            || out.buffer_ms != o.buffer_ms
            || out.dither != o.dither;
        self.settings.output = out.clone();

        self.settings.network_player = want_remote.as_ref().map(|r| r.label()).unwrap_or_default();
        match want_remote {
            Some(r) => {
                if self.remote_name.as_deref() != Some(&r.label()) {
                    self.connect_remote(r);
                }
            }
            None => {
                if self.remote_tx.is_some() {
                    self.disconnect_remote();
                }
                if output_changed {
                    self.engine.send(Cmd::Reconfigure(out));
                    if self.remote_tx.is_none() {
                        self.restore_output_volume();
                    }
                }
            }
        }
        self.update_volume_enabled();
        self.push_output_target();
        self.settings.save();
        self.ui.set_show_settings(false);
        self.queue_next_to_engine();
        if let Some(id) = self.now.as_ref().map(|t| t.id) {
            self.set_now(id);
        }
        self.toast("Settings saved");
    }

    // ------------------------------------------------------------------
    // Network players

    pub(super) fn discover(&mut self) {
        if self.searching_players {
            return;
        }
        self.searching_players = true;
        self.ui.set_searching_players(true);
        self.ui.set_player_status(ss("Searching the network\u{2026}"));
        let tx = self.bg_tx.clone();
        let extra = self.settings.extra_players.clone();
        std::thread::spawn(move || {
            let r = upnp::discover(Duration::from_secs(3), &extra);
            let _ = tx.send(Bg::Renderers(r));
        });
    }

    pub(super) fn on_renderers(&mut self, r: Vec<Renderer>) {
        self.searching_players = false;
        let n = r.len();
        // Keep a connected player listed even if it didn't answer this time.
        let mut r = r;
        if let Some(name) = &self.remote_name {
            if !r.iter().any(|x| &x.label() == name) {
                if let Some(old) = self.renderers.iter().find(|x| &x.label() == name) {
                    r.push(old.clone());
                }
            }
        }
        self.renderers = r;
        self.reconnect_saved_player();
        self.push_players();
        let msg = if n > 0 {
            format!("Found {n} network player(s). Choose one above and press Apply.")
        } else {
            "No Sonos or UPnP players found. If they are on this network, a firewall may be blocking discovery: add a player by its IP address (in the Sonos app: Settings > System > About My System).".to_string()
        };
        self.ui.set_player_status(ss(&msg));
        self.status(if n > 0 { "Network players found" } else { "No network players found" });
    }

    pub(super) fn add_player(&mut self, addr: &str) {
        let addr = addr.trim().to_string();
        if addr.is_empty() {
            return;
        }
        self.ui.set_player_status(ss(format!("Contacting {addr}\u{2026}")));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let r = upnp::probe(&addr).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Bg::PlayerAdded(addr, r));
        });
    }

    pub(super) fn on_player_added(&mut self, addr: String, r: Result<Vec<Renderer>, String>) {
        match r {
            Ok(found) => {
                let first = found.first().map(|f| f.label());
                for f in found {
                    if !self.renderers.iter().any(|x| x.udn == f.udn) {
                        self.renderers.push(f);
                    }
                }
                if !self.settings.extra_players.contains(&addr) {
                    self.settings.extra_players.push(addr.clone());
                    self.settings.save();
                }
                self.reconnect_saved_player();
                self.push_players();
                if let Some(label) = first {
                    if let Some(i) = self.renderers.iter().position(|x| x.label() == label) {
                        self.ui.set_player_index(i as i32 + 1);
                    }
                    self.ui.set_player_status(ss(format!("Added {label}. Press Apply to play through it. It will be remembered.")));
                }
                self.ui.set_add_player_text(ss(""));
            }
            Err(e) => self.ui.set_player_status(ss(format!("Couldn't reach a player at {addr}: {e}"))),
        }
    }

    /// Reconnect to the player chosen last time once discovery finds it.
    fn reconnect_saved_player(&mut self) {
        let want = self.settings.network_player.clone();
        if want.is_empty() || self.remote_tx.is_some() {
            return;
        }
        if let Some(r) = self.renderers.iter().find(|r| super::quick::player_matches(&want, &r.label())).cloned() {
            self.connect_remote(r);
            self.push_output_target();
        }
    }

    pub(super) fn connect_remote(&mut self, r: Renderer) {
        let port = self.settings.stream_port;
        if std::panic::catch_unwind(|| shared_server(port)).is_err() {
            self.toast("Cannot start the streaming server");
            return;
        }
        let session = match RendererSession::new(r.clone()) {
            Ok(s) => s,
            Err(e) => {
                self.toast(&format!("Cannot reach {}: {e}", r.name));
                return;
            }
        };
        let was_playing = self.engine.shared.playing.load(Ordering::Relaxed);
        self.engine.send(Cmd::Stop);
        let (tx, rx) = crossbeam_channel::unbounded::<RemoteCmd>();
        let bg = self.bg_tx.clone();
        let server = MediaServerHandle::new(port);
        std::thread::Builder::new()
            .name("orpheus-remote".into())
            .spawn(move || {
                for cmd in rx {
                    let res: anyhow::Result<()> = match cmd {
                        RemoteCmd::Play(t, next) => {
                            let r = session.play(server.get(), &t);
                            if let (Ok(()), Some(n)) = (&r, next) {
                                let _ = session.set_next(server.get(), &n);
                            }
                            r
                        }
                        RemoteCmd::Pause => session.pause(),
                        RemoteCmd::Resume => session.resume(),
                        RemoteCmd::Stop => session.stop(),
                        RemoteCmd::Seek(ms) => session.seek(ms),
                        RemoteCmd::Volume(v) => session.set_volume(v),
                        RemoteCmd::Poll(gen, with_volume) => {
                            let _ = bg.send(Bg::Remote(gen, session.status(with_volume).map_err(|e| format!("{e:#}"))));
                            Ok(())
                        }
                        RemoteCmd::SetNext(n) => session.set_next(server.get(), &n),
                    };
                    if let Err(e) = res {
                        let _ = bg.send(Bg::Remote(u64::MAX, Err(format!("{e:#}"))));
                    }
                }
            })
            .ok();
        self.remote_tx = Some(tx);
        self.remote_name = Some(r.label());
        self.remote_renderer = Some(r.clone());
        self.ui.set_sonos_connected(r.is_sonos);
        self.remote_bump();
        self.restore_output_volume();
        self.toast(&format!("Now playing through {}", r.name));
        // Carry on with the current track if something was playing locally.
        if self.queue.current.is_some() && was_playing {
            self.play_current();
        }
    }

    pub(super) fn disconnect_remote(&mut self) {
        self.mirror = None;
        self.remote_clock.reset();
        if let Some(tx) = self.remote_tx.take() {
            let _ = tx.send(RemoteCmd::Stop);
        }
        self.remote_name = None;
        self.remote_renderer = None;
        self.ui.set_sonos_connected(false);
        self.ui.set_show_rooms(false);
        self.remote_state = RemoteStatus::default();
        self.restore_output_volume();
    }

    // ------------------------------------------------------------------
    // Mood mixes go straight to the queue (or a new playlist).

    pub(super) fn open_mood(&mut self) {
        self.genres = std::iter::once("Any genre".to_string())
            .chain(self.lib.genres().unwrap_or_default().into_iter().map(|(g, n)| format!("{g}  ({n})")))
            .collect();
        let model: Vec<SharedString> = self.genres.iter().map(ss).collect();
        self.ui.set_genres(ModelRc::from(Rc::new(VecModel::from(model))));
        self.ui.set_genre_choice(0);
        self.ui.set_show_mood(true);
    }

    pub(super) fn generate_mood(&mut self, save: bool) {
        let mood_name = self.ui.get_mood_choice().to_string();
        let gi = self.ui.get_genre_choice();
        let genre =
            if gi > 0 { self.genres.get(gi as usize).map(|g| g.rsplit_once("  (").map(|x| x.0).unwrap_or(g).to_string()) } else { None };
        if mood_name.is_empty() && genre.is_none() {
            self.toast("Pick a mood or a genre first");
            return;
        }
        let req = mood::Request {
            mood: Some(mood_name.clone()).filter(|m| !m.is_empty()),
            genre: genre.clone(),
            target_minutes: self.ui.get_mood_minutes().max(5) as u32,
            favour_rated: if self.ui.get_mood_favour_rated() { 0.6 } else { 0.0 },
            freshness: if self.ui.get_mood_fresh() { 0.6 } else { 0.0 },
            ..Default::default()
        };
        let title = match (&req.mood, &genre) {
            (Some(m), Some(g)) => format!("{m} {g}"),
            (Some(m), None) => format!("{m} mix"),
            (None, Some(g)) => format!("{g} mix"),
            _ => "Mix".into(),
        };
        self.ui.set_show_mood(false);
        let all = self.lib.all_tracks().unwrap_or_default();
        let ids = mood::generate(&all, &req, &mut rand::thread_rng());
        if ids.is_empty() {
            self.toast("Nothing in your library matches that yet. Try a broader genre.");
            return;
        }
        if save {
            if let Ok(pid) = self.lib.create_playlist(&title, &PlaylistKind::Static) {
                let _ = self.lib.append_to_playlist(pid, &ids);
                self.refresh_playlist_tree();
                self.open_playlist_tab(pid);
                self.toast(&format!("Created \u{201C}{title}\u{201D} ({} tracks)", ids.len()));
            }
        } else {
            self.play_collection(&ids, 0);
            self.select_main_tab(0);
        }
    }
}
