// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! The three output selector buttons at the top right of the main window.

use super::copy;
use super::*;
use crate::audio::engine::{available_routes, list_devices_for};
use crate::config::{QuickKind, QuickOutput, QUICK_OUTPUT_SLOTS};
use crate::online::upnp::TransportState;
use crate::QuickOut;

/// Icon names understood by `QuickOut.kind` in ui/main.slint.
const ICON_SPEAKER: &str = "speaker";
const ICON_NETWORK: &str = "network";
const ICON_DAC: &str = "dac";
const ICON_HEADPHONES: &str = "headphones";

const NOT_SET: &str = "Not set";
const NOT_FOUND_SUFFIX: &str = "(not found)";
const DESKTOP_DEFAULT_DEVICE: &str = "Desktop default device";
/// A paused network player is resumed at its position after switching, but
/// not if it had barely started.
const RESUME_AFTER_MS: u64 = 1000;

impl App {
    fn quick_kind(q: &QuickOutput, renderers: &[Renderer]) -> &'static str {
        match q.kind {
            QuickKind::Network => {
                let sonos = renderers
                    .iter()
                    .find(|r| player_matches(&q.player, &r.label()))
                    .map(|r| r.is_sonos)
                    .unwrap_or(q.player.starts_with("Sonos"));
                if sonos {
                    ICON_SPEAKER
                } else {
                    ICON_NETWORK
                }
            }
            _ if q.bit_perfect || Route::from_key(&q.route) == Route::Direct => ICON_DAC,
            _ => ICON_HEADPHONES,
        }
    }

    fn quick_is_active(&self, q: &QuickOutput) -> bool {
        match q.kind {
            QuickKind::Network => self.remote_name.as_deref().is_some_and(|n| player_matches(&q.player, n)),
            QuickKind::Local => {
                let o = &self.settings.output;
                self.remote_tx.is_none() && o.route == q.route && o.device == q.device && o.bit_perfect == q.bit_perfect
            }
            _ => false,
        }
    }

    /// Refresh the selector buttons (labels and which one is lit).
    pub(super) fn push_quick_outputs(&mut self) {
        let v: Vec<QuickOut> = self
            .settings
            .quick_outputs
            .iter()
            .map(|q| QuickOut {
                label: ss(if q.label.is_empty() { quick_default_label(q) } else { q.label.clone() }),
                detail: ss(quick_detail(q)),
                kind: ss(Self::quick_kind(q, &self.renderers)),
                active: self.quick_is_active(q),
                configured: q.is_set(),
            })
            .collect();
        self.ui.set_quick_outputs(ModelRc::from(Rc::new(VecModel::from(v))));
    }

    /// Build the list of outputs offered for each slot in Settings.
    pub(super) fn build_quick_choices(&mut self) {
        let mut local = Vec::new();
        for route in available_routes() {
            let mut devs = list_devices_for(route);
            if route != Route::Direct {
                devs.insert(0, OutDevice { id: String::new(), name: DESKTOP_DEFAULT_DEVICE.into(), detail: String::new() });
            }
            for d in devs {
                if local.iter().any(|q: &QuickOutput| q.route == route.key() && q.device == d.id) {
                    continue;
                }
                local.push(QuickOutput {
                    label: String::new(),
                    kind: QuickKind::Local,
                    route: route.key().to_string(),
                    device: d.id.clone(),
                    device_label: if d.id.is_empty() { String::new() } else { d.name.clone() },
                    bit_perfect: route == Route::Direct,
                    player: String::new(),
                });
            }
        }
        let mut network: Vec<QuickOutput> =
            self.renderers.iter().map(|r| QuickOutput { kind: QuickKind::Network, player: r.label(), ..Default::default() }).collect();
        // Keep saved choices that aren't visible right now (unplugged DAC, player asleep).
        for q in self.settings.quick_outputs.iter().filter(|q| q.is_set()) {
            match q.kind {
                QuickKind::Local if !local.iter().any(|c| c.route == q.route && c.device == q.device) => {
                    local.push(QuickOutput { label: String::new(), ..q.clone() })
                }
                QuickKind::Network if !network.iter().any(|c| player_matches(&q.player, &c.player)) => {
                    network.push(QuickOutput { label: String::new(), ..q.clone() })
                }
                _ => {}
            }
        }
        let local_count = local.len();
        let mut all = vec![QuickOutput::default()];
        all.extend(local);
        all.extend(network);

        let present = |c: &QuickOutput| -> bool {
            match c.kind {
                QuickKind::Local => {
                    let r = Route::from_key(&c.route);
                    c.device.is_empty() || list_devices_for(r).iter().any(|d| d.id == c.device)
                }
                QuickKind::Network => self.renderers.iter().any(|r| player_matches(&c.player, &r.label())),
                _ => true,
            }
        };
        let labels: Vec<SharedString> = all
            .iter()
            .map(|c| match c.kind {
                QuickKind::Unused => ss(NOT_SET),
                _ => {
                    let base = quick_detail(c);
                    ss(if present(c) { base } else { format!("{base} {NOT_FOUND_SUFFIX}") })
                }
            })
            .collect();
        self.ui.set_qo_choices(ModelRc::from(Rc::new(VecModel::from(labels))));
        self.ui.set_qo_local_count(local_count as i32);

        let slots = self.settings.quick_outputs.clone();
        for (i, q) in slots.iter().enumerate().take(QUICK_OUTPUT_SLOTS) {
            let idx = if q.is_set() {
                all.iter()
                    .position(|c| {
                        c.kind == q.kind
                            && match q.kind {
                                QuickKind::Network => player_matches(&q.player, &c.player),
                                _ => c.route == q.route && c.device == q.device,
                            }
                    })
                    .unwrap_or(0)
            } else {
                0
            };
            self.set_quick_slot_ui(i, idx as i32, &q.label, q.bit_perfect);
        }
        self.qo_candidates = all;
    }

    fn set_quick_slot_ui(&self, slot: usize, idx: i32, label: &str, bp: bool) {
        let ui = &self.ui;
        match slot {
            0 => {
                ui.set_qo_choice_0(idx);
                ui.set_qo_label_0(ss(label));
                ui.set_qo_bp_0(bp);
            }
            1 => {
                ui.set_qo_choice_1(idx);
                ui.set_qo_label_1(ss(label));
                ui.set_qo_bp_1(bp);
            }
            _ => {
                ui.set_qo_choice_2(idx);
                ui.set_qo_label_2(ss(label));
                ui.set_qo_bp_2(bp);
            }
        }
    }

    /// A different output was picked for a slot: suggest a label and bit-perfect setting.
    pub(super) fn quick_choice_changed(&mut self, slot: i32, idx: i32) {
        let Some(c) = self.qo_candidates.get(idx.max(0) as usize).cloned() else { return };
        let label = if c.is_set() { quick_default_label(&c) } else { String::new() };
        self.set_quick_slot_ui(slot as usize, idx, &label, c.bit_perfect);
    }

    /// Read the three slots back from the Settings dialog.
    pub(super) fn read_quick_settings(&mut self) {
        let ui = &self.ui;
        let slots = [
            (ui.get_qo_choice_0(), ui.get_qo_label_0(), ui.get_qo_bp_0()),
            (ui.get_qo_choice_1(), ui.get_qo_label_1(), ui.get_qo_bp_1()),
            (ui.get_qo_choice_2(), ui.get_qo_label_2(), ui.get_qo_bp_2()),
        ];
        let mut out = Vec::new();
        for (idx, label, bp) in slots {
            let mut q = self.qo_candidates.get(idx.max(0) as usize).cloned().unwrap_or_default();
            if q.is_set() {
                q.label = label.trim().to_string();
                q.bit_perfect = q.kind == QuickKind::Local && bp;
            }
            out.push(q);
        }
        if !self.qo_candidates.is_empty() {
            self.settings.quick_outputs = out;
        }
    }

    /// One of the selector buttons was pressed.
    pub(super) fn quick_output(&mut self, slot: i32) {
        let Some(q) = self.settings.quick_outputs.get(slot.max(0) as usize).cloned() else { return };
        if !q.is_set() || self.quick_is_active(&q) {
            return;
        }
        let name = if q.label.is_empty() { quick_default_label(&q) } else { q.label.clone() };
        match q.kind {
            QuickKind::Local => {
                // Pick up where the network player was, if it was playing.
                let resume =
                    self.remote_tx.is_some().then(|| (self.remote_state.state == TransportState::Playing, self.remote_state.position_ms));
                if self.remote_tx.is_some() {
                    self.disconnect_remote();
                }
                self.settings.network_player.clear();
                let o = &mut self.settings.output;
                o.route = q.route.clone();
                o.device = q.device.clone();
                o.device_label = q.device_label.clone();
                o.bit_perfect = q.bit_perfect;
                self.engine.send(Cmd::Reconfigure(self.settings.output.clone()));
                self.restore_output_volume();
                if let Some((true, pos)) = resume {
                    self.play_current();
                    if pos > RESUME_AFTER_MS {
                        self.seek_ms(pos);
                    }
                }
                self.update_volume_enabled();
                self.queue_next_to_engine();
                self.toast(&copy::output_selected(&name));
            }
            QuickKind::Network => {
                self.settings.network_player = q.player.clone();
                match self.renderers.iter().find(|r| player_matches(&q.player, &r.label())).cloned() {
                    Some(r) => {
                        if self.remote_tx.is_some() {
                            self.disconnect_remote();
                        }
                        self.connect_remote(r);
                        self.update_volume_enabled();
                    }
                    None => {
                        self.toast(&copy::looking_for_player(&name));
                        if self.remote_tx.is_some() {
                            self.disconnect_remote();
                        }
                        self.discover();
                    }
                }
            }
            _ => {}
        }
        self.settings.save();
        self.push_output_target();
        self.push_quick_outputs();
        if let Some(id) = self.now.as_ref().map(|t| t.id) {
            self.set_now(id);
        }
    }
}

/// Does a discovered player's label match a saved one? Sonos group labels change
/// as rooms are grouped ("Sonos: Living Room + Kitchen"), so a saved room also
/// matches a group that it leads, and the other way round.
pub(super) fn player_matches(saved: &str, label: &str) -> bool {
    if saved == label {
        return true;
    }
    let room = |s: &str| s.split(" + ").next().unwrap_or(s).trim().to_string();
    saved.starts_with("Sonos: ") && label.starts_with("Sonos: ") && room(saved) == room(label)
}

/// A short button label: "Arcam rPAC", "Living Room", "PipeWire default".
fn quick_default_label(q: &QuickOutput) -> String {
    match q.kind {
        QuickKind::Network => q.player.split_once(": ").map(|x| x.1).unwrap_or(&q.player).split(" + ").next().unwrap_or("").to_string(),
        QuickKind::Local if q.device_label.is_empty() => format!("{} default", Route::from_key(&q.route).short()),
        QuickKind::Local => q.device_label.clone(),
        _ => String::new(),
    }
}

/// The long description used in Settings and tooltips.
fn quick_detail(q: &QuickOutput) -> String {
    match q.kind {
        QuickKind::Network => q.player.clone(),
        QuickKind::Local => {
            let r = Route::from_key(&q.route);
            let dev = if q.device_label.is_empty() { DESKTOP_DEFAULT_DEVICE.to_string() } else { q.device_label.clone() };
            let path = if r == Route::Direct { "Direct ALSA" } else { r.short() };
            format!("{path} \u{00B7} {dev}")
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::player_matches;

    #[test]
    fn sonos_rooms_match_their_groups() {
        assert!(player_matches("Sonos: Living Room", "Sonos: Living Room + Kitchen"));
        assert!(player_matches("Sonos: Living Room + Kitchen", "Sonos: Living Room"));
        assert!(!player_matches("Sonos: Kitchen", "Sonos: Living Room + Kitchen"));
        assert!(!player_matches("UPnP: Box", "UPnP: Box 2"));
    }
}
