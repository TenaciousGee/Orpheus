// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Settings > Sound: equaliser, crossfeed, balance, width and LADSPA plugins.

use super::keys;

/// Plugin control values this large are shown without decimals.
const WHOLE_NUMBERS_FROM: f32 = 100.0;
use super::copy;
use super::*;
use crate::audio::dsp::{PluginSlot, EQ_PRESETS};
use crate::audio::ladspa::{self, PluginInfo};
use crate::{DspControl, DspPlugin};

impl App {
    /// Send the settings to the audio thread and refresh the tab.
    pub(super) fn apply_dsp(&mut self) {
        self.engine.shared.dsp.set(self.settings.dsp.clone());
        self.push_dsp_ui();
    }

    pub(super) fn push_dsp_ui(&mut self) {
        let d = &self.settings.dsp;
        let ui = &self.ui;
        ui.set_dsp_enabled(d.enabled);
        ui.set_dsp_bypassed(ss(if !d.enabled {
            ""
        } else if self.remote_tx.is_some() {
            "A network player is playing: it receives the music untouched, so processing only applies to this computer's outputs."
        } else if self.settings.output.bit_perfect {
            "Bit-perfect output is on, so processing is bypassed. Turn bit-perfect off in Output (or use a quick output without it) to hear it."
        } else {
            ""
        }));
        ui.set_dsp_eq_enabled(d.eq_enabled);
        ui.set_dsp_eq(ModelRc::from(Rc::new(VecModel::from(d.eq_gains.to_vec()))));
        let names: Vec<SharedString> = EQ_PRESETS.iter().map(|p| ss(p.0)).chain(std::iter::once(ss("Custom"))).collect();
        ui.set_dsp_eq_presets(ModelRc::from(Rc::new(VecModel::from(names))));
        let pi = EQ_PRESETS.iter().position(|p| p.1 == d.eq_gains).unwrap_or(EQ_PRESETS.len());
        ui.set_dsp_eq_preset(pi as i32);
        let pre = d.preamp_db() as f32;
        ui.set_dsp_preamp(if d.eq_auto_preamp { pre } else { d.eq_preamp });
        ui.set_dsp_auto_preamp(d.eq_auto_preamp);
        ui.set_dsp_preamp_text(ss(copy::eq_level(pre)));
        ui.set_dsp_crossfeed(d.crossfeed);
        ui.set_dsp_crossfeed_level(d.crossfeed_level as i32);
        ui.set_dsp_balance(d.balance);
        ui.set_dsp_width(d.width);
        let plugins: Vec<DspPlugin> = d
            .plugins
            .iter()
            .map(|p| {
                let info = self.plugin_info(p);
                let controls: Vec<DspControl> = info
                    .map(|i| {
                        i.controls
                            .iter()
                            .enumerate()
                            .map(|(k, c)| {
                                let v = p.controls.get(k).copied().unwrap_or(c.default);
                                DspControl {
                                    name: ss(&c.name),
                                    value: v,
                                    min: c.min,
                                    max: c.max,
                                    toggle: c.toggle,
                                    text: ss(if c.integer {
                                        format!("{}", v.round())
                                    } else if v.abs() >= WHOLE_NUMBERS_FROM {
                                        format!("{v:.0}")
                                    } else {
                                        format!("{v:.2}")
                                    }),
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                DspPlugin {
                    name: ss(&p.name),
                    maker: ss(self
                        .plugin_cache
                        .iter()
                        .find(|i| i.path == p.path && i.label == p.label)
                        .map(|i| i.maker.as_str())
                        .unwrap_or("")),
                    enabled: p.enabled,
                    controls: ModelRc::from(Rc::new(VecModel::from(controls))),
                }
            })
            .collect();
        ui.set_dsp_plugins(ModelRc::from(Rc::new(VecModel::from(plugins))));
        let f = self.plugin_filter.to_lowercase();
        self.plugin_view = self
            .plugin_list
            .iter()
            .enumerate()
            .filter(|(_, i)| f.is_empty() || i.name.to_lowercase().contains(&f) || i.maker.to_lowercase().contains(&f))
            .map(|(k, _)| k)
            .collect();
        let avail: Vec<SharedString> = self
            .plugin_view
            .iter()
            .map(|&k| &self.plugin_list[k])
            .map(|i| ss(format!("{}{}", i.name, if i.audio_in == 2 { "  (stereo)" } else { "" })))
            .collect();
        ui.set_dsp_plugins_found(!self.plugin_list.is_empty());
        ui.set_dsp_available(ModelRc::from(Rc::new(VecModel::from(avail))));
        self.push_dsp_badge();
    }

    fn plugin_info(&self, p: &PluginSlot) -> Option<PluginInfo> {
        self.plugin_cache.iter().find(|i| i.path == p.path && i.label == p.label).cloned()
    }

    /// Show "DSP" next to the format while processing is really applied.
    pub(super) fn push_dsp_badge(&self) {
        let on = self.settings.dsp.active() && !self.settings.output.bit_perfect && self.remote_tx.is_none();
        self.ui.set_dsp_on(on);
    }

    pub(super) fn dsp_filter(&mut self, f: &str) {
        self.plugin_filter = f.trim().to_string();
        self.push_dsp_ui();
        self.ui.set_dsp_add_index(if self.plugin_view.is_empty() { -1 } else { 0 });
    }

    pub(super) fn dsp_scan_plugins(&mut self) {
        self.plugin_list = ladspa::scan().into_iter().filter(|p| p.usable()).collect();
        for i in &self.plugin_list {
            if !self.plugin_cache.iter().any(|c| c.path == i.path && c.label == i.label) {
                self.plugin_cache.push(i.clone());
            }
        }
        if self.plugin_list.is_empty() {
            self.toast(copy::NO_LADSPA_PLUGINS);
        }
        self.ui.set_dsp_add_index(if self.plugin_list.is_empty() { -1 } else { 0 });
        self.push_dsp_ui();
    }

    /// Load descriptions for plugins already in the chain (for their controls).
    pub(super) fn load_plugin_descriptions(&mut self) {
        for p in self.settings.dsp.plugins.clone() {
            if self.plugin_info(&p).is_none() {
                if let Some(i) = ladspa::describe(&p.path, &p.label) {
                    self.plugin_cache.push(i);
                }
            }
        }
    }

    pub(super) fn dsp_set(&mut self, key: &str, i: i32, v: f32) {
        let d = &mut self.settings.dsp;
        let idx = i.max(0) as usize;
        match key {
            keys::sound::ENABLED => d.enabled = v > 0.5,
            "eq_enabled" => d.eq_enabled = v > 0.5,
            keys::sound::EQ => {
                if let Some(g) = d.eq_gains.get_mut(idx) {
                    *g = v.clamp(-12.0, 12.0);
                }
                d.enabled = true;
            }
            "eq_preset" => {
                if let Some((name, g)) = EQ_PRESETS.get(idx) {
                    d.eq_gains = *g;
                    d.eq_preset = name.to_string();
                    d.eq_enabled = true;
                    d.enabled = d.enabled || idx > 0;
                }
            }
            keys::sound::PREAMP => d.eq_preamp = v.clamp(-12.0, 12.0),
            "auto_preamp" => {
                d.eq_auto_preamp = v > 0.5;
                if d.eq_auto_preamp {
                    d.eq_preamp = 0.0;
                }
            }
            keys::sound::CROSSFEED => {
                d.crossfeed = v > 0.5;
                if d.crossfeed {
                    d.enabled = true;
                }
            }
            "crossfeed_level" => d.crossfeed_level = idx.min(2),
            keys::sound::BALANCE => d.balance = v.clamp(-1.0, 1.0),
            keys::sound::WIDTH => d.width = v.clamp(0.0, 2.0),
            "plugin_add" => {
                if let Some(info) = self.plugin_view.get(idx).and_then(|&k| self.plugin_list.get(k)).cloned() {
                    d.plugins.push(PluginSlot {
                        enabled: true,
                        path: info.path.clone(),
                        label: info.label.clone(),
                        name: info.name.clone(),
                        controls: info.controls.iter().map(|c| c.default).collect(),
                    });
                    d.enabled = true;
                }
            }
            "plugin_enabled" => {
                if let Some(p) = d.plugins.get_mut(idx) {
                    p.enabled = v > 0.5;
                }
            }
            "plugin_remove" => {
                if idx < d.plugins.len() {
                    d.plugins.remove(idx);
                }
            }
            "plugin_up" if idx > 0 && idx < d.plugins.len() => d.plugins.swap(idx, idx - 1),
            "plugin_down" if idx + 1 < d.plugins.len() => d.plugins.swap(idx, idx + 1),
            "plugin_reset" => {
                let info =
                    d.plugins.get(idx).and_then(|p| self.plugin_cache.iter().find(|c| c.path == p.path && c.label == p.label)).cloned();
                if let (Some(p), Some(info)) = (self.settings.dsp.plugins.get_mut(idx), info) {
                    p.controls = info.controls.iter().map(|c| c.default).collect();
                }
            }
            "plugin_control" => {
                let (pi, ci) = (idx / 1000, idx % 1000);
                let info =
                    d.plugins.get(pi).and_then(|p| self.plugin_cache.iter().find(|c| c.path == p.path && c.label == p.label)).cloned();
                if let (Some(p), Some(info)) = (self.settings.dsp.plugins.get_mut(pi), info) {
                    if p.controls.len() < info.controls.len() {
                        p.controls.extend(info.controls[p.controls.len()..].iter().map(|c| c.default));
                    }
                    if let (Some(slot), Some(c)) = (p.controls.get_mut(ci), info.controls.get(ci)) {
                        let mut v = v.clamp(c.min, c.max);
                        if c.integer || c.toggle {
                            v = v.round();
                        }
                        *slot = v;
                    }
                }
            }
            _ => {}
        }
        self.apply_dsp();
        self.dsp_dirty = true;
    }
}
