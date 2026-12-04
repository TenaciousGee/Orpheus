// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Colour themes.
//!
//! The equipment themes borrow their faceplate finish, dial-window glass and
//! lamp colours from the receivers and amplifiers they are named after. The UI
//! is split into three zones that map onto a piece of hi-fi:
//!
//! * the transport bar is the **faceplate** (`face_*`),
//! * the seek bar, visualisers and output selector lamps are the **dial
//!   window** (`glass_*`) and its **lighting** (`glow_*`, `needle`),
//! * the library and queue are ordinary surfaces (`bg`, `panel`...), tinted
//!   to sit well next to the faceplate.

use slint::Color;

#[derive(Clone, Copy, Debug)]
pub struct ThemeDef {
    pub key: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    pub light: bool,
    pub bg: u32,
    pub panel: u32,
    pub panel_2: u32,
    pub raised: u32,
    pub line: u32,
    pub text: u32,
    pub text_dim: u32,
    pub text_faint: u32,
    pub accent: u32,
    pub danger: u32,
    pub ok: u32,
    pub face_top: u32,
    pub face_bottom: u32,
    pub face_text: u32,
    pub face_text_dim: u32,
    pub face_line: u32,
    pub glass: u32,
    pub glass_tile: u32,
    pub glass_text: u32,
    pub glow: u32,
    pub glow_bright: u32,
    pub glow_deep: u32,
    pub needle: u32,
    /// Neutral themes let the chosen accent colour light the dials as well.
    pub glow_follows_accent: bool,
    /// Needle VU meters: lamp-lit face, printing and needle.
    pub vu_face: u32,
    pub vu_ink: u32,
    pub vu_needle: u32,
    /// The play button's lamp, when it isn't the accent colour.
    pub play: Option<u32>,
}

const ORPHEUS: ThemeDef = ThemeDef {
    key: "orpheus",
    name: "Orpheus Gold",
    note: "Black and gold, after the Orpheus lyre",
    light: false,
    bg: 0x0a0a0b,
    panel: 0x111113,
    panel_2: 0x17171a,
    raised: 0x1e1e22,
    line: 0x2a2a2f,
    text: 0xece6da,
    text_dim: 0x8e887d,
    text_faint: 0x5c5850,
    accent: 0xd4a85a,
    danger: 0xe0644f,
    ok: 0x7fbf7a,
    face_top: 0x16151a,
    face_bottom: 0x0f0f11,
    face_text: 0xece6da,
    face_text_dim: 0x8e887d,
    face_line: 0x2a2a2f,
    glass: 0x0a0a0b,
    glass_tile: 0x141416,
    glass_text: 0x6b6458,
    glow: 0xd4a85a,
    glow_bright: 0xf6dfa8,
    glow_deep: 0x6b4c1e,
    needle: 0xf2d28e,
    glow_follows_accent: true,
    vu_face: 0xf0d9a0,
    vu_ink: 0x2a1c08,
    vu_needle: 0x1a1206,
    play: None,
};

const SX838: ThemeDef = ThemeDef {
    key: "sx838",
    name: "Pioneer",
    note: "After the SX-838: silver face, black dial glass, ice-blue lamps",
    light: false,
    bg: 0x0b0d10,
    panel: 0x12151a,
    panel_2: 0x181c22,
    raised: 0x1f242b,
    line: 0x2a3038,
    text: 0xe6edf3,
    text_dim: 0x8b96a3,
    text_faint: 0x57616d,
    accent: 0x5cc8ff,
    danger: 0xff4a3d,
    ok: 0x6fd08a,
    face_top: 0xd3d6da,
    face_bottom: 0x9ea2a8,
    face_text: 0x15181c,
    face_text_dim: 0x464c54,
    face_line: 0x7d838b,
    glass: 0x05080c,
    glass_tile: 0x0a1016,
    glass_text: 0x3f7fa6,
    glow: 0x4fb8f0,
    glow_bright: 0xc4ecff,
    glow_deep: 0x0d3a5c,
    needle: 0xff4a3d,
    glow_follows_accent: false,
    vu_face: 0xc4e8fb,
    vu_ink: 0x0b2a40,
    vu_needle: 0xd8322a,
    play: None,
};

const CR2020: ThemeDef = ThemeDef {
    key: "cr2020",
    name: "Yamaha",
    note: "After the CR-2020: satin aluminium, warm incandescent lamps",
    light: true,
    bg: 0xd9d7d2,
    panel: 0xe6e4df,
    panel_2: 0xefeee9,
    raised: 0xf8f7f3,
    line: 0xbcb8af,
    text: 0x1c1a16,
    text_dim: 0x55504a,
    text_faint: 0x88837a,
    accent: 0xa8722c,
    danger: 0xc0392b,
    ok: 0x4f8a3a,
    face_top: 0xebe8e2,
    face_bottom: 0xbab5ab,
    face_text: 0x1c1a16,
    face_text_dim: 0x5c564c,
    face_line: 0x9c968b,
    glass: 0x0d0b08,
    glass_tile: 0x17130d,
    glass_text: 0xa0855a,
    glow: 0xffc978,
    glow_bright: 0xfff1d6,
    glow_deep: 0x5a3d14,
    needle: 0xff9a3c,
    glow_follows_accent: false,
    vu_face: 0xf7e0b0,
    vu_ink: 0x2b1d0a,
    vu_needle: 0x1c140a,
    play: None,
};

const MARANTZ2230: ThemeDef = ThemeDef {
    key: "marantz2230",
    name: "Marantz",
    note: "After the 2230: champagne face, the Marantz blue dial",
    light: false,
    bg: 0x0c0d10,
    panel: 0x121419,
    panel_2: 0x181b21,
    raised: 0x1f2229,
    line: 0x2b2f37,
    text: 0xece6da,
    text_dim: 0x939087,
    text_faint: 0x5f5d57,
    accent: 0x4a8fe0,
    danger: 0xe2403a,
    ok: 0x6fbf7a,
    face_top: 0xdccba4,
    face_bottom: 0xa69370,
    face_text: 0x1d1912,
    face_text_dim: 0x574c3b,
    face_line: 0x8c7c5a,
    glass: 0x071225,
    glass_tile: 0x0b1a33,
    glass_text: 0x6f9fd8,
    glow: 0x4a9df0,
    glow_bright: 0xcfe4ff,
    glow_deep: 0x12305e,
    needle: 0xe2403a,
    glow_follows_accent: false,
    vu_face: 0x9fc8f6,
    vu_ink: 0x071c3c,
    vu_needle: 0xc8302a,
    play: None,
};

const SANSUI9090DB: ThemeDef = ThemeDef {
    key: "sansui9090db",
    name: "Sansui",
    note: "After the 9090DB: silver face, blue dial, orange needle",
    light: false,
    bg: 0x0a0b0d,
    panel: 0x111316,
    panel_2: 0x171a1e,
    raised: 0x1e2126,
    line: 0x2a2e34,
    text: 0xe8ebee,
    text_dim: 0x8f959d,
    text_faint: 0x5a6068,
    accent: 0xff8a2a,
    danger: 0xff4d3d,
    ok: 0x3ccf6a,
    face_top: 0xd0d2d4,
    face_bottom: 0xa0a3a7,
    face_text: 0x16181b,
    face_text_dim: 0x4c5056,
    face_line: 0x82868c,
    glass: 0x04070c,
    glass_tile: 0x08101a,
    glass_text: 0x4f86c0,
    glow: 0x6ab7ff,
    glow_bright: 0xd6ecff,
    glow_deep: 0x14365e,
    needle: 0xff8a2a,
    glow_follows_accent: false,
    vu_face: 0xacd5ff,
    vu_ink: 0x08203d,
    vu_needle: 0xe8701a,
    play: None,
};

const MA5300: ThemeDef = ThemeDef {
    key: "ma5300",
    name: "McIntosh",
    note: "After the MA5300: black glass, blue meters, red power lamp",
    light: false,
    bg: 0x050506,
    panel: 0x0b0b0d,
    panel_2: 0x111114,
    raised: 0x18181c,
    line: 0x24242a,
    text: 0xe8f0ec,
    text_dim: 0x7f8d87,
    text_faint: 0x4b5652,
    accent: 0x00a650,
    danger: 0xff4d3d,
    ok: 0x00a650,
    face_top: 0x121215,
    face_bottom: 0x040405,
    face_text: 0x7fe0a8,
    face_text_dim: 0x2f9a5e,
    face_line: 0x1e2622,
    glass: 0x02060a,
    glass_tile: 0x041019,
    glass_text: 0x2a7fa6,
    glow: 0x0090c0,
    glow_bright: 0xa8ecff,
    glow_deep: 0x003a52,
    needle: 0xf2f8ff,
    glow_follows_accent: false,
    vu_face: 0x52c3f0,
    vu_ink: 0x02141c,
    vu_needle: 0x050505,
    play: Some(0xd8262a),
};

const DARK: ThemeDef = ThemeDef {
    key: "dark",
    name: "Dark",
    note: "Neutral dark",
    light: false,
    bg: 0x111214,
    panel: 0x17181b,
    panel_2: 0x1d1f23,
    raised: 0x25272c,
    line: 0x30333a,
    text: 0xe8e9eb,
    text_dim: 0x9a9da3,
    text_faint: 0x62666d,
    accent: 0x4a8fe0,
    danger: 0xe0644f,
    ok: 0x6fbf7a,
    face_top: 0x1d1f23,
    face_bottom: 0x16171a,
    face_text: 0xe8e9eb,
    face_text_dim: 0x9a9da3,
    face_line: 0x30333a,
    glass: 0x0c0d0f,
    glass_tile: 0x15161a,
    glass_text: 0x62666d,
    glow: 0x4a8fe0,
    glow_bright: 0xcfe2fa,
    glow_deep: 0x1a3556,
    needle: 0xe8e9eb,
    glow_follows_accent: true,
    vu_face: 0xe0e3e7,
    vu_ink: 0x1b1e23,
    vu_needle: 0x1b1e23,
    play: None,
};

const LIGHT: ThemeDef = ThemeDef {
    key: "light",
    name: "Light",
    note: "Neutral light",
    light: true,
    bg: 0xeef0f3,
    panel: 0xf9fafb,
    panel_2: 0xf1f3f6,
    raised: 0xffffff,
    line: 0xd5d9df,
    text: 0x15171a,
    text_dim: 0x575d6a,
    text_faint: 0x9298a3,
    accent: 0x2f6fd6,
    danger: 0xc8392b,
    ok: 0x2f8f46,
    face_top: 0xffffff,
    face_bottom: 0xe9ecf0,
    face_text: 0x15171a,
    face_text_dim: 0x575d6a,
    face_line: 0xd5d9df,
    glass: 0xf4f6f9,
    glass_tile: 0xffffff,
    glass_text: 0x8a909a,
    glow: 0x2f6fd6,
    glow_bright: 0x173d80,
    glow_deep: 0xb9cdee,
    needle: 0xc8392b,
    glow_follows_accent: true,
    vu_face: 0xf7f3e8,
    vu_ink: 0x1e1e1e,
    vu_needle: 0x111111,
    play: None,
};

/// Every theme in the order shown in Settings. "system" is resolved to Dark or Light.
pub const THEMES: &[ThemeDef] = &[ORPHEUS, SX838, CR2020, MARANTZ2230, SANSUI9090DB, MA5300, DARK, LIGHT];

pub const SYSTEM_KEY: &str = "system";
pub const SYSTEM_NAME: &str = "Match system";
pub const SYSTEM_NOTE: &str = "Dark or Light, following your desktop setting";

/// Accent colours. The receiver-inspired ones come first among their hue family.
pub const ACCENTS: &[(&str, u32)] = &[
    ("Orpheus Gold", 0xd4a85a),
    ("Champagne", 0xc9b48a),
    ("Amber", 0xffb000),
    ("Incandescent", 0xffd59a),
    ("Valve Orange", 0xff7a1a),
    ("Sansui Needle", 0xff8a2a),
    ("Copper", 0xc06a3e),
    ("Signal Red", 0xe0443e),
    ("Crimson", 0xb3203a),
    ("Rose", 0xe86a92),
    ("Magenta", 0xc2459e),
    ("Violet", 0x8e6ad8),
    ("Indigo", 0x5b5fd6),
    ("Marantz Blue", 0x4a8fe0),
    ("Pioneer Blue", 0x1f7fd8),
    ("Ice Blue", 0x5fc8ff),
    ("McIntosh Meter Blue", 0x0090c0),
    ("Teal", 0x1aa59a),
    ("Aqua", 0x3fd0c9),
    ("McIntosh Green", 0x00a650),
    ("Emerald", 0x2fbf71),
    ("Lime", 0x9ccc3a),
    ("Olive", 0x8a8f3a),
    ("Sand", 0xc8b18a),
    ("Silver", 0xb8bcc4),
    ("Graphite", 0x6b7280),
];

#[cfg(test)]
pub fn theme_keys() -> impl Iterator<Item = &'static str> {
    THEMES.iter().map(|t| t.key).chain(std::iter::once(SYSTEM_KEY))
}

/// Resolve a saved theme key (and the desktop's dark preference) to a definition.
pub fn resolve(key: &str, system_dark: bool) -> &'static ThemeDef {
    if key == SYSTEM_KEY {
        return by_key(if system_dark { "dark" } else { "light" });
    }
    // The SX-1080 theme was retired; its users move to the other Pioneer theme.
    let key = if key == "sx1080" { "sx838" } else { key };
    by_key(key)
}

pub fn by_key(key: &str) -> &'static ThemeDef {
    THEMES.iter().find(|t| t.key == key).unwrap_or(&THEMES[0])
}

pub fn accent_by_name(name: &str) -> Option<u32> {
    ACCENTS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, c)| *c)
}

// ---------------------------------------------------------------------------
// Colour helpers

pub fn rgb(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

pub fn col(c: u32) -> Color {
    let [r, g, b] = rgb(c);
    Color::from_rgb_u8(r, g, b)
}

fn cola(c: u32, a: f32) -> Color {
    let [r, g, b] = rgb(c);
    Color::from_argb_u8((a.clamp(0.0, 1.0) * 255.0).round() as u8, r, g, b)
}

pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let (a, b) = (rgb(a), rgb(b));
    let m = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round().clamp(0.0, 255.0) as u32;
    (m(0) << 16) | (m(1) << 8) | m(2)
}

/// Relative luminance (sRGB, WCAG).
pub fn luminance(c: u32) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b] = rgb(c);
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// Colours the user can set one by one in Settings > Appearance: (token, label, group).
pub const CUSTOM: &[(&str, &str, &str)] = &[
    ("bg", "Window background", "Panels"),
    ("left-bg", "Library and playlists panel", "Panels"),
    ("centre-bg", "Queue panel", "Panels"),
    ("right-bg", "Artwork and lyrics panel", "Panels"),
    ("status-bg", "Status bar", "Panels"),
    ("panel", "Dialogs", "Panels"),
    ("panel-2", "Fields and chips", "Panels"),
    ("raised", "Menus and pop-ups", "Panels"),
    ("line", "Lines and dividers", "Panels"),
    ("selected", "Selection highlight", "Panels"),
    ("text", "Main text", "Text"),
    ("text-dim", "Secondary text", "Text"),
    ("text-faint", "Faint text", "Text"),
    ("danger", "Loved hearts and warnings", "Text"),
    ("face-top", "Faceplate (top)", "Transport bar"),
    ("face-bottom", "Faceplate (bottom)", "Transport bar"),
    ("face-text", "Faceplate text", "Transport bar"),
    ("face-text-dim", "Faceplate labels", "Transport bar"),
    ("play", "Play button", "Transport bar"),
    ("glass", "Visuals background", "Visuals"),
    ("glass-tile", "Visual tiles", "Visuals"),
    ("glass-text", "Visual labels", "Visuals"),
    ("glow", "Lamps, meters and waveform", "Visuals"),
    ("glow-bright", "Meter highlights", "Visuals"),
    ("needle", "Peak markers and pointer", "Visuals"),
    ("vu-face", "VU meter face", "Visuals"),
    ("vu-ink", "VU meter printing", "Visuals"),
    ("vu-needle", "VU meter needle", "Visuals"),
];

pub fn parse_hex(s: &str) -> Option<u32> {
    let h = s.trim().trim_start_matches('#');
    let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect::<String>() } else { h.to_string() };
    (h.len() == 6).then(|| u32::from_str_radix(&h, 16).ok()).flatten()
}

pub fn hex(c: u32) -> String {
    format!("#{c:06x}")
}

/// The full set of resolved colours for the UI: every token, with its alpha.
#[derive(Clone, Debug)]
pub struct Resolved {
    pub light: bool,
    map: std::collections::BTreeMap<&'static str, (u32, f32)>,
}

impl Resolved {
    pub fn new(def: &ThemeDef, accent_override: Option<u32>) -> Self {
        Self::with_overrides(def, accent_override, &Default::default())
    }

    pub fn with_overrides(def: &ThemeDef, accent_override: Option<u32>, overrides: &std::collections::BTreeMap<String, String>) -> Self {
        let d = def;
        let light = d.light;
        let accent = accent_override.unwrap_or(d.accent);
        let (glow, glow_bright, glow_deep) = if d.glow_follows_accent && accent_override.is_some() {
            if d.glass_is_light() {
                (accent, mix(accent, 0x000000, 0.45), mix(accent, 0xffffff, 0.65))
            } else {
                (accent, mix(accent, 0xffffff, 0.6), mix(accent, 0x000000, 0.65))
            }
        } else {
            (d.glow, d.glow_bright, d.glow_deep)
        };
        let glass_light = d.glass_is_light();
        let mut m = std::collections::BTreeMap::new();
        let mut put = |k: &'static str, c: u32, a: f32| {
            m.insert(k, (c, a));
        };
        put("bg", d.bg, 1.0);
        put("panel", d.panel, 1.0);
        put("panel-2", d.panel_2, 1.0);
        put("raised", d.raised, 1.0);
        put("line", d.line, 1.0);
        put("left-bg", d.panel, 1.0);
        put("centre-bg", d.bg, 1.0);
        put("right-bg", d.panel, 1.0);
        put("status-bg", d.panel, 1.0);
        put("hover", d.text, if light { 0.05 } else { 0.06 });
        put("selected", accent, if light { 0.2 } else { 0.16 });
        put("text", d.text, 1.0);
        put("text-dim", d.text_dim, 1.0);
        put("text-faint", d.text_faint, 1.0);
        put("accent", accent, 1.0);
        put("danger", d.danger, 1.0);
        put("ok", d.ok, 1.0);
        put("face-top", d.face_top, 1.0);
        put("face-bottom", d.face_bottom, 1.0);
        put("face-text", d.face_text, 1.0);
        put("face-text-dim", d.face_text_dim, 1.0);
        put("face-line", d.face_line, 1.0);
        put("glass", d.glass, 1.0);
        put("glass-tile", d.glass_tile, 1.0);
        put("glass-text", d.glass_text, 1.0);
        put("glass-line", if glass_light { 0x000000 } else { 0xffffff }, if glass_light { 0.06 } else { 0.04 });
        put("glow", glow, 1.0);
        put("glow-bright", glow_bright, 1.0);
        put("glow-deep", glow_deep, 1.0);
        put("needle", d.needle, 1.0);
        put("shadow", 0x000000, if light { 0.28 } else { 0.75 });
        put("vu-face", d.vu_face, 1.0);
        put("vu-ink", d.vu_ink, 1.0);
        put("vu-needle", d.vu_needle, 1.0);
        put("vu-red", 0xc4271f, 1.0);
        put("play", d.play.unwrap_or(accent), 1.0);
        // The user's own colours win.
        for (k, v) in overrides {
            if let (Some((key, _, _)), Some(c)) = (CUSTOM.iter().find(|c| c.0 == k), parse_hex(v)) {
                m.insert(key, (c, 1.0));
            }
        }
        // Colours worked out from others, after the user's choices.
        let get = |m: &std::collections::BTreeMap<&str, (u32, f32)>, k: &str| m[k].0;
        let acc = get(&m, "accent");
        m.insert("accent-bright", (if light { mix(acc, 0x000000, 0.2) } else { mix(acc, 0xffffff, 0.35) }, 1.0));
        m.insert("accent-deep", (mix(acc, 0x000000, 0.45), 1.0));
        m.insert("on-accent", (if luminance(acc) > 0.36 { 0x141210 } else { 0xffffff }, 1.0));
        let play = get(&m, "play");
        m.insert("on-play", (if luminance(play) > 0.36 { 0x141210 } else { 0xffffff }, 1.0));
        let face = get(&m, "vu-face");
        m.insert("vu-edge", (mix(face, 0x000000, 0.42), 1.0));
        Resolved { light, map: m }
    }

    /// A token's colour (without alpha).
    pub fn get(&self, key: &str) -> u32 {
        self.map.get(key).map(|c| c.0).unwrap_or(0)
    }

    /// Waveform colours: (played, not yet played).
    pub fn waveform(&self) -> ([u8; 4], [u8; 4]) {
        let played = rgb(self.get("glow"));
        let rest = rgb(mix(self.get("glass"), self.get("glass-text"), 0.55));
        ([played[0], played[1], played[2], 255], [rest[0], rest[1], rest[2], 255])
    }

    /// Colour ramp for the spectrogram, from the dial glass up through its lighting.
    pub fn ramp(&self) -> [(f32, [f32; 3]); 4] {
        let f = |c: u32| {
            let [r, g, b] = rgb(c);
            [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
        };
        [(0.0, f(self.get("glass"))), (0.35, f(self.get("glow-deep"))), (0.7, f(self.get("glow"))), (1.0, f(self.get("glow-bright")))]
    }
}

impl ThemeDef {
    pub fn glass_is_light(&self) -> bool {
        luminance(self.glass) > 0.4
    }
}

macro_rules! apply_theme {
    ($g:expr, $r:expr) => {{
        let g = $g;
        let r: &Resolved = $r;
        g.set_light(r.light);
        for (k, (c, a)) in r.map.iter() {
            let c = cola(*c, *a);
            match *k {
                "bg" => g.set_bg(c),
                "panel" => g.set_panel(c),
                "panel-2" => g.set_panel_2(c),
                "raised" => g.set_raised(c),
                "line" => g.set_line(c),
                "left-bg" => g.set_left_bg(c),
                "centre-bg" => g.set_centre_bg(c),
                "right-bg" => g.set_right_bg(c),
                "status-bg" => g.set_status_bg(c),
                "hover" => g.set_hover(c),
                "selected" => g.set_selected(c),
                "text" => g.set_text(c),
                "text-dim" => g.set_text_dim(c),
                "text-faint" => g.set_text_faint(c),
                "accent" => g.set_accent(c),
                "accent-bright" => g.set_accent_bright(c),
                "accent-deep" => g.set_accent_deep(c),
                "on-accent" => g.set_on_accent(c),
                "danger" => g.set_danger(c),
                "ok" => g.set_ok(c),
                "face-top" => g.set_face_top(c),
                "face-bottom" => g.set_face_bottom(c),
                "face-text" => g.set_face_text(c),
                "face-text-dim" => g.set_face_text_dim(c),
                "face-line" => g.set_face_line(c),
                "glass" => g.set_glass(c),
                "glass-tile" => g.set_glass_tile(c),
                "glass-text" => g.set_glass_text(c),
                "glass-line" => g.set_glass_line(c),
                "glow" => g.set_glow(c),
                "glow-bright" => g.set_glow_bright(c),
                "glow-deep" => g.set_glow_deep(c),
                "needle" => g.set_needle(c),
                "shadow" => g.set_shadow(c),
                "vu-face" => g.set_vu_face(c),
                "vu-edge" => g.set_vu_edge(c),
                "vu-ink" => g.set_vu_ink(c),
                "vu-needle" => g.set_vu_needle(c),
                "vu-red" => g.set_vu_red(c),
                "play" => g.set_play(c),
                "on-play" => g.set_on_play(c),
                other => log::debug!("theme: unknown token {other}"),
            }
        }
    }};
}

pub fn apply(ui: &crate::AppWindow, vis: Option<&crate::VisualiserWindow>, r: &Resolved) {
    use slint::ComponentHandle;
    apply_theme!(ui.global::<crate::Theme>(), r);
    if let Some(v) = vis {
        apply_theme!(v.global::<crate::Theme>(), r);
    }
}

// ---------------------------------------------------------------------------
// Desktop light / dark preference

/// `Some(true)` when the desktop prefers dark, `Some(false)` for light, `None` if unknown.
pub fn system_prefers_dark() -> Option<bool> {
    portal_color_scheme().or_else(gsettings_color_scheme).or_else(kde_color_scheme)
}

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(cmd).args(args).stderr(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The XDG desktop portal: 0 no preference, 1 dark, 2 light.
fn portal_color_scheme() -> Option<bool> {
    let args = [
        "--user",
        "call",
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
        "ReadOne",
        "ss",
        "org.freedesktop.appearance",
        "color-scheme",
    ];
    let v = run("busctl", &args).and_then(|s| s.split_whitespace().last().and_then(|n| n.parse::<u32>().ok())).or_else(|| {
        let s = run(
            "gdbus",
            &[
                "call",
                "--session",
                "--dest",
                "org.freedesktop.portal.Desktop",
                "--object-path",
                "/org/freedesktop/portal/desktop",
                "--method",
                "org.freedesktop.portal.Settings.Read",
                "org.freedesktop.appearance",
                "color-scheme",
            ],
        )?;
        parse_gdbus_uint(&s)
    })?;
    match v {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

fn parse_gdbus_uint(s: &str) -> Option<u32> {
    let i = s.find("uint32")?;
    s[i + 6..].trim_start().chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()
}

fn gsettings_color_scheme() -> Option<bool> {
    if let Some(s) = run("gsettings", &["get", "org.gnome.desktop.interface", "color-scheme"]) {
        if s.contains("prefer-dark") {
            return Some(true);
        }
        if s.contains("prefer-light") {
            return Some(false);
        }
    }
    let theme = run("gsettings", &["get", "org.gnome.desktop.interface", "gtk-theme"])?;
    let t = theme.trim().trim_matches('\'');
    if t.is_empty() {
        return None;
    }
    Some(t.to_ascii_lowercase().contains("dark"))
}

fn kde_color_scheme() -> Option<bool> {
    let path = directories::BaseDirs::new()?.config_dir().join("kdeglobals");
    let text = std::fs::read_to_string(path).ok()?;
    kde_parse(&text)
}

fn kde_parse(text: &str) -> Option<bool> {
    let mut section = "";
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line;
            continue;
        }
        if section == "[Colors:Window]" {
            if let Some(v) = line.strip_prefix("BackgroundNormal=") {
                let p: Vec<u32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                if p.len() >= 3 {
                    return Some(luminance((p[0] << 16) | (p[1] << 8) | p[2]) < 0.3);
                }
            }
        }
    }
    text.lines().find_map(|l| l.trim().strip_prefix("ColorScheme=")).map(|s| s.to_ascii_lowercase().contains("dark"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enough_accents_and_unique_keys() {
        assert!(ACCENTS.len() >= 24);
        let mut keys: Vec<_> = theme_keys().collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), THEMES.len() + 1);
        assert!(CUSTOM.len() >= 24);
        assert_eq!(parse_hex("#a0b"), Some(0xaa00bb));
        assert_eq!(parse_hex("12ab3F"), Some(0x12ab3f));
    }

    #[test]
    fn system_resolves_to_dark_or_light() {
        assert_eq!(resolve("system", true).key, "dark");
        assert_eq!(resolve("system", false).key, "light");
        assert_eq!(resolve("nonsense", true).key, "orpheus");
        assert_eq!(resolve("sx1080", true).key, "sx838");
        // Every customisable colour reaches the UI, and the user's choice wins.
        let mut o = std::collections::BTreeMap::new();
        o.insert("centre-bg".to_string(), "#123456".to_string());
        let r = Resolved::with_overrides(by_key("ma5300"), None, &o);
        assert_eq!(r.get("centre-bg"), 0x123456);
        assert_eq!(r.get("play"), 0xd8262a);
        for (k, _, _) in CUSTOM {
            assert!(r.map.contains_key(k), "{k}");
        }
    }

    #[test]
    fn text_is_readable_on_every_surface() {
        // WCAG contrast of at least 4.5:1 for body text on panels and faceplates.
        let contrast = |a: u32, b: u32| {
            let (la, lb) = (luminance(a) + 0.05, luminance(b) + 0.05);
            la.max(lb) / la.min(lb)
        };
        for t in THEMES {
            assert!(contrast(t.text, t.panel) >= 4.5, "{} text on panel", t.name);
            assert!(contrast(t.face_text, t.face_top) >= 4.5, "{} text on faceplate", t.name);
            assert!(contrast(t.face_text, t.face_bottom) >= 4.5, "{} text on faceplate bottom", t.name);
            assert!(contrast(t.vu_ink, t.vu_face) >= 7.0, "{} VU meter printing", t.name);
        }
    }

    #[test]
    fn parses_desktop_answers() {
        assert_eq!(parse_gdbus_uint("(<<uint32 1>>,)"), Some(1));
        assert_eq!(parse_gdbus_uint("(<uint32 2>,)"), Some(2));
        assert_eq!(kde_parse("[Colors:Window]\nBackgroundNormal=32,35,38\n"), Some(true));
        assert_eq!(kde_parse("[General]\nColorScheme=BreezeLight\n"), Some(false));
    }
}
