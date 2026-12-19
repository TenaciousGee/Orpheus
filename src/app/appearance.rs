// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Themes, accent colours and following the desktop's light or dark setting.

use super::keys;

/// Asking the desktop whether it's in dark mode goes over D-Bus; don't hold
/// up start-up for longer than this.
const DARK_MODE_QUERY_TIMEOUT_MS: u64 = 400;
/// Grey swatches in the colour picker, from black to white.
const GREY_SWATCHES: u32 = 14;
const MIN_WAVEFORM_PX: (f32, f32) = (64.0, 16.0);
const MAX_THEME_NAME_CHARS: usize = 60;
/// Exported theme presets: `name.orpheus-theme`, TOML with a short header.
const THEME_FILE_EXTENSION: &str = "orpheus-theme";
const THEME_FILE_HEADER: &str = "# Orpheus theme preset\nformat = 1\n";
use super::copy;
use super::*;
use crate::themes::{self, Resolved, ACCENTS, THEMES};
use crate::{ColourSlot, ThemeCard};

/// Visualiser palettes in the order shown in Settings.
const PALETTES: [&str; 5] = ["theme", "gold", "ice", "fire", "mono"];

impl App {
    /// Work out the desktop preference (briefly waiting for it), apply the saved
    /// theme and start watching for changes.
    pub(super) fn init_theme(&mut self) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            crate::util::send_or_drop(&tx, themes::system_prefers_dark());
        });
        if let Ok(Some(d)) = rx.recv_timeout(Duration::from_millis(DARK_MODE_QUERY_TIMEOUT_MS)) {
            self.system_dark = d;
        }
        let bg = self.bg_tx.clone();
        let mut last = Some(self.system_dark);
        std::thread::Builder::new()
            .name("orpheus-appearance".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_secs(4));
                let now = themes::system_prefers_dark();
                if now.is_some() && now != last {
                    last = now;
                    if bg.send(Bg::SystemDark(now.unwrap_or(true))).is_err() {
                        break;
                    }
                }
            })
            .ok();

        self.push_theme_cards();
        let accents: Vec<slint::Color> = ACCENTS.iter().map(|(_, c)| themes::col(*c)).collect();
        self.ui.set_accents(ModelRc::from(Rc::new(VecModel::from(accents))));
        let names: Vec<SharedString> = ACCENTS.iter().map(|(n, _)| ss(n)).collect();
        self.ui.set_accent_names(ModelRc::from(Rc::new(VecModel::from(names))));
        let hexes: Vec<SharedString> = ACCENTS.iter().map(|(_, c)| ss(themes::hex(*c))).collect();
        self.ui.set_accent_hex(ModelRc::from(Rc::new(VecModel::from(hexes))));
        let greys: Vec<SharedString> = (0..GREY_SWATCHES)
            .map(|i| {
                let v = (i as f32 / (GREY_SWATCHES - 1) as f32 * 255.0).round() as u32;
                ss(themes::hex((v << 16) | (v << 8) | v))
            })
            .collect();
        self.ui.set_grey_hex(ModelRc::from(Rc::new(VecModel::from(greys))));
        self.apply_theme();
    }

    /// Push the current theme to both windows, the waveform and the spectrogram.
    pub(super) fn apply_theme(&mut self) {
        // A preset is its base theme with its own accent and colours; the user's
        // current changes go on top of that.
        let (base, base_accent, mut colours) = self.base_of_current();
        for (k, v) in &self.settings.colours {
            colours.insert(k.clone(), v.clone());
        }
        let def = themes::resolve(&base, self.system_dark);
        let accent_name = if self.settings.accent.is_empty() { base_accent } else { self.settings.accent.clone() };
        let accent = themes::accent_by_name(&accent_name);
        self.theme = Resolved::with_overrides(def, accent, &colours);
        themes::apply(&self.ui, self.vis_win.as_ref(), &self.theme);

        let ti = self.card_keys().iter().position(|k| *k == self.settings.theme).unwrap_or(0);
        self.ui.set_theme_index(ti as i32);
        self.ui.set_theme_is_custom(self.current_custom().is_some());
        let ai = ACCENTS.iter().position(|(n, _)| n.eq_ignore_ascii_case(&self.settings.accent));
        self.ui.set_accent_index(ai.map(|i| i as i32).unwrap_or(-1));
        self.ui.set_set_palette(PALETTES.iter().position(|p| *p == self.settings.visuals.palette).unwrap_or(0) as i32);
        self.apply_palette();
        self.render_waveform();
        self.push_colour_slots();
    }

    /// The list of individually customisable colours, with their current values.
    fn push_colour_slots(&self) {
        let slots: Vec<ColourSlot> = themes::CUSTOM
            .iter()
            .map(|(k, label, group)| ColourSlot {
                key: ss(k),
                label: ss(label),
                group: ss(group),
                colour: themes::col(self.theme.get(k)),
                hex: ss(themes::hex(self.theme.get(k))),
                custom: self.settings.colours.contains_key(*k),
            })
            .collect();
        self.ui.set_colour_slots(ModelRc::from(Rc::new(VecModel::from(slots))));
        self.ui.set_colours_customised(!self.settings.colours.is_empty());
    }

    pub(super) fn colour_set(&mut self, i: i32, value: &str) {
        let Some((key, _, _)) = themes::CUSTOM.get(i.max(0) as usize) else { return };
        let Some(c) = themes::parse_hex(value) else {
            self.toast(copy::HEX_COLOUR_HELP);
            return;
        };
        self.settings.colours.insert(key.to_string(), themes::hex(c));
        self.apply_theme();
        self.ui.set_colour_hex(ss(themes::hex(c)));
        self.settings.save();
    }

    /// Lighter (positive) or darker (negative) by a step.
    pub(super) fn colour_nudge(&mut self, i: i32, step: f32) {
        let Some((key, _, _)) = themes::CUSTOM.get(i.max(0) as usize) else { return };
        let c = self.theme.get(key);
        let n = if step > 0.0 { themes::mix(c, 0xffffff, step) } else { themes::mix(c, 0x000000, -step) };
        self.colour_set(i, &themes::hex(n));
    }

    pub(super) fn colour_reset(&mut self, i: i32) {
        if let Some((key, _, _)) = themes::CUSTOM.get(i.max(0) as usize) {
            self.settings.colours.remove(*key);
            self.apply_theme();
            self.ui.set_colour_hex(ss(themes::hex(self.theme.get(key))));
            self.settings.save();
        }
    }

    pub(super) fn colours_reset_all(&mut self) {
        self.settings.colours.clear();
        self.apply_theme();
        self.settings.save();
    }

    pub(super) fn apply_palette(&mut self) {
        let p = if self.settings.visuals.palette == "theme" {
            Palette::Custom(self.theme.ramp())
        } else {
            Palette::from_name(&self.settings.visuals.palette)
        };
        self.analyser.set_palette(p);
    }

    pub(super) fn render_waveform(&mut self) {
        let now = self.now.as_ref().map(|t| t.id);
        let Some((id, wf)) = &self.wave else { return };
        if Some(*id) != now {
            return;
        }
        // Draw at the size it is shown, in physical pixels.
        let scale = self.ui.window().scale_factor().max(1.0);
        let (w, h) = (
            (self.wave_size.0 * scale).round().max(MIN_WAVEFORM_PX.0) as usize,
            (self.wave_size.1 * scale).round().max(MIN_WAVEFORM_PX.1) as usize,
        );
        let (played, rest) = self.theme.waveform();
        self.ui.set_wave_played(rgba_image(w as u32, h as u32, &waveform::render(wf, w, h, played)));
        self.ui.set_wave_rest(rgba_image(w as u32, h as u32, &waveform::render(wf, w, h, rest)));
        self.ui.set_has_waveform(true);
    }

    pub(super) fn theme_chosen(&mut self, i: i32) {
        let Some(key) = self.card_keys().get(i.max(0) as usize).cloned() else { return };
        if let Some(name) = key.strip_prefix(CUSTOM_PREFIX) {
            self.select_preset(name);
            return;
        }
        self.settings.theme = key;
        // Choosing a theme always restores it exactly as designed.
        self.settings.accent.clear();
        self.settings.colours.clear();
        self.ui.set_colour_edit(-1);
        self.apply_theme();
        self.settings.save();
    }

    pub(super) fn accent_chosen(&mut self, i: i32) {
        self.settings.accent = if i < 0 { String::new() } else { ACCENTS.get(i as usize).map(|a| a.0.to_string()).unwrap_or_default() };
        self.apply_theme();
        self.settings.save();
    }

    pub(super) fn palette_chosen(&mut self, i: i32) {
        self.settings.visuals.palette = PALETTES[i.clamp(0, PALETTES.len() as i32 - 1) as usize].to_string();
        self.apply_palette();
        self.settings.save();
    }

    pub(super) fn on_system_dark(&mut self, dark: bool) {
        self.system_dark = dark;
        if self.settings.theme == themes::SYSTEM_KEY {
            self.apply_theme();
        }
    }
}

fn card(t: &themes::ThemeDef) -> ThemeCard {
    ThemeCard {
        name: ss(t.name),
        note: ss(t.note),
        face: themes::col(t.face_top),
        accent: themes::col(t.accent),
        glass: themes::col(t.glass),
        glow: themes::col(t.glow),
        bg: themes::col(t.bg),
        split: false,
        split_bg: themes::col(t.bg),
    }
}

// ---------------------------------------------------------------------------
// Presets: saving, choosing, importing and exporting

const CUSTOM_PREFIX: &str = "custom:";

fn custom_key(name: &str) -> String {
    format!("{CUSTOM_PREFIX}{name}")
}

/// Names that belong to the built-in themes (case-insensitive).
fn is_builtin_name(name: &str) -> bool {
    let n = name.trim();
    THEMES.iter().any(|t| t.name.eq_ignore_ascii_case(n) || t.key.eq_ignore_ascii_case(n))
        || n.eq_ignore_ascii_case(themes::SYSTEM_NAME)
        || n.eq_ignore_ascii_case("system")
}

impl App {
    /// Keys of the theme cards, in the order shown.
    fn card_keys(&self) -> Vec<String> {
        THEMES
            .iter()
            .map(|t| t.key.to_string())
            .chain(std::iter::once(themes::SYSTEM_KEY.to_string()))
            .chain(self.settings.custom_themes.iter().map(|c| custom_key(&c.name)))
            .collect()
    }

    fn current_custom(&self) -> Option<&crate::config::CustomTheme> {
        let name = self.settings.theme.strip_prefix(CUSTOM_PREFIX)?;
        self.settings.custom_themes.iter().find(|c| c.name == name)
    }

    /// What the colours are before the user's unsaved changes: the theme, or a preset.
    fn base_of_current(&self) -> (String, String, std::collections::BTreeMap<String, String>) {
        match self.current_custom() {
            Some(c) => (c.base.clone(), c.accent.clone(), c.colours.clone()),
            None => (self.settings.theme.clone(), String::new(), Default::default()),
        }
    }

    fn resolve_custom(&self, c: &crate::config::CustomTheme) -> Resolved {
        let def = themes::resolve(&c.base, self.system_dark);
        Resolved::with_overrides(def, themes::accent_by_name(&c.accent), &c.colours)
    }

    pub(super) fn push_theme_cards(&self) {
        let mut cards: Vec<ThemeCard> = THEMES.iter().map(card).collect();
        let (d, l) = (themes::by_key("dark"), themes::by_key("light"));
        cards.push(ThemeCard {
            name: ss(themes::SYSTEM_NAME),
            note: ss(themes::SYSTEM_NOTE),
            face: themes::col(d.face_top),
            accent: themes::col(l.accent),
            glass: themes::col(d.glass),
            glow: themes::col(d.glow),
            bg: themes::col(d.bg),
            split: true,
            split_bg: themes::col(l.bg),
        });
        for c in &self.settings.custom_themes {
            let r = self.resolve_custom(c);
            let base_name = if c.base == themes::SYSTEM_KEY { themes::SYSTEM_NAME } else { themes::resolve(&c.base, true).name };
            cards.push(ThemeCard {
                name: ss(&c.name),
                note: ss(copy::preset_based_on(base_name)),
                face: themes::col(r.get("face-top")),
                accent: themes::col(r.get("accent")),
                glass: themes::col(r.get("glass")),
                glow: themes::col(r.get("glow")),
                bg: themes::col(r.get("centre-bg")),
                split: false,
                split_bg: themes::col(r.get("centre-bg")),
            });
        }
        self.ui.set_themes(ModelRc::from(Rc::new(VecModel::from(cards))));
    }

    pub(super) fn theme_action(&mut self, act: &str) {
        match act {
            keys::theme::SAVE => {
                let suggestion = self.current_custom().map(|c| c.name.clone()).unwrap_or_else(|| "My theme".into());
                self.prompt("save-theme", "Save appearance as a preset", &suggestion);
            }
            keys::theme::DELETE => {
                let Some(c) = self.current_custom().cloned() else { return };
                self.settings.custom_themes.retain(|x| x.name != c.name);
                self.settings.theme = if c.base.is_empty() { "orpheus".into() } else { c.base.clone() };
                self.settings.colours.clear();
                self.settings.accent.clear();
                self.push_theme_cards();
                self.apply_theme();
                self.settings.save();
                self.toast(&copy::preset_deleted(&c.name));
            }
            keys::theme::EXPORT => self.export_theme(),
            keys::theme::IMPORT => self.import_theme(),
            _ => {}
        }
    }

    /// The appearance as it is now, as a preset called `name`.
    fn snapshot(&self, name: &str) -> crate::config::CustomTheme {
        let (base, base_accent, mut colours) = self.base_of_current();
        for (k, v) in &self.settings.colours {
            colours.insert(k.clone(), v.clone());
        }
        let accent = if self.settings.accent.is_empty() { base_accent } else { self.settings.accent.clone() };
        crate::config::CustomTheme { name: name.trim().to_string(), base, accent, colours, palette: self.settings.visuals.palette.clone() }
    }

    /// From the name prompt. Returns false (keeping the prompt open) if the name can't be used.
    pub(super) fn save_theme_preset(&mut self, name: &str) -> bool {
        let name = name.trim();
        if is_builtin_name(name) {
            self.toast(&copy::built_in_theme(name));
            return false;
        }
        let preset = self.snapshot(name);
        let replaced = match self.settings.custom_themes.iter_mut().find(|c| c.name.eq_ignore_ascii_case(name)) {
            Some(c) => {
                *c = preset.clone();
                true
            }
            None => {
                self.settings.custom_themes.push(preset.clone());
                false
            }
        };
        self.select_preset(&preset.name);
        self.toast(&copy::preset_saved(name, replaced));
        true
    }

    fn select_preset(&mut self, name: &str) {
        self.settings.theme = custom_key(name);
        self.settings.colours.clear();
        self.settings.accent.clear();
        if let Some(p) = self.current_custom().map(|c| c.palette.clone()).filter(|p| !p.is_empty()) {
            self.settings.visuals.palette = p;
        }
        self.push_theme_cards();
        self.apply_theme();
        self.settings.save();
    }

    fn export_theme(&mut self) {
        let name = self.current_custom().map(|c| c.name.clone()).unwrap_or_else(|| {
            let d = themes::resolve(&self.settings.theme, self.system_dark);
            if self.settings.colours.is_empty() && self.settings.accent.is_empty() {
                d.name.to_string()
            } else {
                copy::customised_theme(d.name)
            }
        });
        let preset = self.snapshot(&name);
        let Some(dest) = rfd::FileDialog::new()
            .set_title(copy::DIALOG_EXPORT_THEME)
            .set_file_name(format!("{}.{THEME_FILE_EXTENSION}", name.replace(['/', '\\'], "-")))
            .add_filter(copy::FILTER_THEME, &[THEME_FILE_EXTENSION])
            .save_file()
        else {
            return;
        };
        let written = toml::to_string_pretty(&preset)
            .map_err(anyhow::Error::from)
            .and_then(|body| Ok(std::fs::write(&dest, format!("{THEME_FILE_HEADER}{body}"))?));
        match written {
            Ok(_) => self.toast(&copy::exported_theme(&name)),
            Err(e) => self.toast(&copy::could_not_export(e)),
        }
    }

    fn import_theme(&mut self) {
        let Some(src) = rfd::FileDialog::new()
            .set_title(copy::DIALOG_IMPORT_THEME)
            .add_filter(copy::FILTER_THEME, &[THEME_FILE_EXTENSION, "toml"])
            .pick_file()
        else {
            return;
        };
        match std::fs::read_to_string(&src).map_err(|e| e.to_string()).and_then(|t| parse_theme_file(&t)) {
            Ok(mut p) => {
                if p.name.is_empty() {
                    p.name = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Imported theme".into());
                }
                // Never take over a built-in name, nor silently replace another preset.
                if is_builtin_name(&p.name) {
                    p.name = copy::imported_name(&p.name);
                }
                let base = p.name.clone();
                let mut n = 2;
                while self.settings.custom_themes.iter().any(|c| c.name.eq_ignore_ascii_case(&p.name)) || is_builtin_name(&p.name) {
                    p.name = format!("{base} {n}");
                    n += 1;
                }
                let name = p.name.clone();
                self.settings.custom_themes.push(p);
                self.select_preset(&name);
                self.toast(&copy::imported_theme(&name));
            }
            Err(e) => self.toast(&copy::not_a_theme_file(e)),
        }
    }
}

/// Read and tidy an exported theme: unknown bases, colours and accents are dropped.
pub(super) fn parse_theme_file(text: &str) -> Result<crate::config::CustomTheme, String> {
    #[derive(serde::Deserialize)]
    struct File {
        #[serde(flatten)]
        theme: crate::config::CustomTheme,
    }
    let f: File = toml::from_str(text).map_err(|e| e.message().to_string())?;
    let mut t = f.theme;
    t.name = t.name.trim().chars().take(MAX_THEME_NAME_CHARS).collect();
    if t.base != themes::SYSTEM_KEY && !THEMES.iter().any(|d| d.key == t.base) && t.base != "sx1080" {
        t.base = "orpheus".into();
    }
    if themes::accent_by_name(&t.accent).is_none() {
        t.accent.clear();
    }
    t.colours.retain(|k, v| themes::CUSTOM.iter().any(|c| c.0 == k) && themes::parse_hex(v).is_some());
    if !["theme", "gold", "ice", "fire", "mono", ""].contains(&t.palette.as_str()) {
        t.palette.clear();
    }
    if t.colours.is_empty() && t.accent.is_empty() && t.base == "orpheus" && t.name.is_empty() {
        return Err("no theme settings found".into());
    }
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_files_round_trip_and_are_checked() {
        let mut colours = std::collections::BTreeMap::new();
        colours.insert("centre-bg".to_string(), "#202024".to_string());
        colours.insert("nonsense".to_string(), "#ffffff".to_string());
        colours.insert("text".to_string(), "not a colour".to_string());
        let p = crate::config::CustomTheme {
            name: "Studio".into(),
            base: "ma5300".into(),
            accent: "Amber".into(),
            colours,
            palette: "theme".into(),
        };
        let text = format!("format = 1\n{}", toml::to_string_pretty(&p).unwrap());
        let back = parse_theme_file(&text).unwrap();
        assert_eq!(back.base, "ma5300");
        assert_eq!(back.accent, "Amber");
        assert_eq!(back.colours.len(), 1);
        assert!(parse_theme_file("this is not toml = = ").is_err());
        assert!(is_builtin_name("mcintosh"));
        assert!(is_builtin_name("Match system"));
        assert!(!is_builtin_name("My McIntosh"));
    }
}
