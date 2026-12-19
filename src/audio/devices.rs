// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Output routes and devices.
//!
//! An output is chosen in two steps: the *route* (how audio reaches the
//! hardware) and the *device* on that route.
//!
//! * **Direct**: ALSA `hw:` access to a sound card. Bit-perfect, exclusive.
//! * **PipeWire** / **PulseAudio**: through the sound server to a specific sink,
//!   using the ALSA plugins' `NODE` / `DEVICE` arguments, so a USB DAC can be
//!   chosen without changing the desktop's default output.
//! * **System default**: whatever the desktop is currently using.
//!
//! Only real devices are listed. ALSA plugin names such as `lavrate`,
//! `samplerate` or `speexrate` (sample-rate converters) are never shown.

use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    Default,
    Direct,
    PipeWire,
    Pulse,
}

impl Route {
    /// The name stored in settings.
    pub fn key(self) -> &'static str {
        match self {
            Route::Default => "default",
            Route::Direct => "direct",
            Route::PipeWire => "pipewire",
            Route::Pulse => "pulse",
        }
    }

    /// The route for a settings name; unknown names fall back to the desktop sound server.
    pub fn from_key(s: &str) -> Route {
        match s {
            "direct" => Route::Direct,
            "pipewire" => Route::PipeWire,
            "pulse" => Route::Pulse,
            _ => Route::Default,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Route::Direct => "Direct to hardware (ALSA, bit-perfect)",
            Route::PipeWire => "PipeWire",
            Route::Pulse => "PulseAudio",
            Route::Default => "System default output",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Route::Direct => "Direct",
            Route::PipeWire => "PipeWire",
            Route::Pulse => "PulseAudio",
            Route::Default => "System default",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutDevice {
    /// Route-specific identifier (ALSA `CARD=..,DEV=..`, PipeWire node name, Pulse sink name).
    pub id: String,
    /// Human name, e.g. "Arcam rPAC".
    pub name: String,
    /// Extra detail, e.g. "USB-Audio · Arcam rPAC at usb-0000:00:14.0-2".
    pub detail: String,
}

/// The ALSA PCM name that opens `id` on `route`.
pub fn pcm_name(route: Route, id: &str) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', ""));
    match route {
        Route::Default => "default".into(),
        Route::Direct if id.is_empty() => "default".into(),
        Route::Direct => format!("hw:{id}"),
        Route::PipeWire if id.is_empty() => "pipewire".into(),
        Route::PipeWire => format!("pipewire:NODE={}", q(id)),
        Route::Pulse if id.is_empty() => "pulse".into(),
        Route::Pulse => format!("pulse:DEVICE={}", q(id)),
    }
}

fn alsa_pcm_hints() -> Vec<String> {
    alsa::device_name::HintIter::new_str(None, "pcm").map(|it| it.filter_map(|h| h.name).collect()).unwrap_or_default()
}

fn running(process: &str) -> bool {
    Command::new("pgrep").args(["-x", process]).output().map(|o| o.status.success()).unwrap_or(false)
}

/// A sound server's socket in the user's runtime directory. Inside a Flatpak
/// the host's processes can't be seen, but the sockets it was given can.
fn socket(rel: &str) -> bool {
    std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|d| std::path::Path::new(&d).join(rel).exists())
}

fn pipewire_up() -> bool {
    socket("pipewire-0") || running("pipewire")
}

fn pulse_up() -> bool {
    socket("pulse/native") || std::env::var_os("PULSE_SERVER").is_some() || running("pulseaudio") || running("pipewire-pulse")
}

/// Routes usable on this machine, most direct first.
pub fn available_routes() -> Vec<Route> {
    let hints = alsa_pcm_hints();
    let has_hint = |n: &str| hints.iter().any(|h| h == n);
    let mut v = Vec::new();
    if !direct_devices().is_empty() {
        v.push(Route::Direct);
    }
    if has_hint("pipewire") && pipewire_up() {
        v.push(Route::PipeWire);
    }
    if has_hint("pulse") && pulse_up() {
        v.push(Route::Pulse);
    }
    v.push(Route::Default);
    v
}

/// The playback devices available on a route.
pub fn devices(route: Route) -> Vec<OutDevice> {
    match route {
        Route::Direct => direct_devices(),
        Route::PipeWire => pipewire_sinks(),
        Route::Pulse => pulse_sinks(),
        Route::Default => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Direct (ALSA hardware)

/// Sound cards that can be opened directly (ALSA `hw:`), for bit-perfect playback.
pub fn direct_devices() -> Vec<OutDevice> {
    let cards = std::fs::read_to_string("/proc/asound/cards").unwrap_or_default();
    let pcm = std::fs::read_to_string("/proc/asound/pcm").unwrap_or_default();
    parse_direct(&cards, &pcm)
}

struct CardInfo {
    index: u32,
    id: String,
    driver: String,
    name: String,
    long: String,
}

fn parse_cards(text: &str) -> Vec<CardInfo> {
    let mut out: Vec<CardInfo> = Vec::new();
    for line in text.lines() {
        // " 1 [rPAC           ]: USB-Audio - Arcam rPAC"
        let t = line.trim_start();
        if let Some(open) = t.find('[') {
            if let (Ok(index), Some(close)) = (t[..open].trim().parse::<u32>(), t.find("]:")) {
                let id = t[open + 1..close].trim().to_string();
                let rest = t[close + 2..].trim();
                let (driver, name) = rest.split_once(" - ").unwrap_or(("", rest));
                out.push(CardInfo { index, id, driver: driver.trim().into(), name: name.trim().into(), long: String::new() });
                continue;
            }
        }
        if let Some(last) = out.last_mut() {
            if last.long.is_empty() && !t.is_empty() {
                last.long = t.to_string();
            }
        }
    }
    out
}

fn parse_direct(cards: &str, pcm: &str) -> Vec<OutDevice> {
    let cards = parse_cards(cards);
    // "01-00: USB Audio : USB Audio : playback 1 : capture 1"
    let mut pcms: Vec<(u32, u32, String)> = Vec::new();
    for line in pcm.lines() {
        if !line.contains("playback") {
            continue;
        }
        let Some((ids, rest)) = line.split_once(':') else { continue };
        let Some((c, d)) = ids.trim().split_once('-') else { continue };
        let (Ok(c), Ok(d)) = (c.parse::<u32>(), d.parse::<u32>()) else { continue };
        let name = rest.split(':').next().unwrap_or("").trim().to_string();
        pcms.push((c, d, name));
    }
    let mut out = Vec::new();
    for card in &cards {
        let mine: Vec<_> = pcms.iter().filter(|p| p.0 == card.index).collect();
        for (_, dev, pname) in &mine {
            let name = if mine.len() > 1 { format!("{} \u{00B7} {}", card.name, pname) } else { card.name.clone() };
            let detail = if card.long.is_empty() { card.driver.clone() } else { format!("{} \u{00B7} {}", card.driver, card.long) };
            out.push(OutDevice { id: format!("CARD={},DEV={}", card.id, dev), name, detail });
        }
    }
    out
}

// ---------------------------------------------------------------------------
// PipeWire / PulseAudio sinks

/// PipeWire's audio sinks, from `pw-dump`.
pub fn pipewire_sinks() -> Vec<OutDevice> {
    if let Ok(out) = Command::new("pw-dump").output() {
        if out.status.success() {
            let v = parse_pw_dump(&String::from_utf8_lossy(&out.stdout));
            if !v.is_empty() {
                return v;
            }
        }
    }
    // pipewire-pulse speaks the PulseAudio protocol, and sink names are node names.
    pulse_sinks()
}

fn parse_pw_dump(json: &str) -> Vec<OutDevice> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    let mut out = Vec::new();
    for obj in v.as_array().into_iter().flatten() {
        if obj["type"] != "PipeWire:Interface:Node" {
            continue;
        }
        let p = &obj["info"]["props"];
        if p["media.class"] != "Audio/Sink" {
            continue;
        }
        let Some(name) = p["node.name"].as_str() else { continue };
        let desc = p["node.description"].as_str().or(p["node.nick"].as_str()).unwrap_or(name);
        let api = p["device.api"].as_str().unwrap_or("");
        let detail = match api {
            "alsa" => format!("ALSA \u{00B7} {name}"),
            "bluez5" => format!("Bluetooth \u{00B7} {name}"),
            "" => name.to_string(),
            a => format!("{a} \u{00B7} {name}"),
        };
        out.push(OutDevice { id: name.to_string(), name: desc.to_string(), detail });
    }
    out
}

/// PulseAudio sinks, through libpulse if it loads, otherwise `pactl`.
pub fn pulse_sinks() -> Vec<OutDevice> {
    let v = pulse_sinks_pactl();
    if !v.is_empty() {
        return v;
    }
    // No pactl (a Flatpak, say): ask libpulse directly.
    super::pulse::sinks()
}

pub(crate) fn pulse_sinks_pactl() -> Vec<OutDevice> {
    match Command::new("pactl").env("LC_ALL", "C").args(["list", "sinks"]).output() {
        Ok(o) if o.status.success() => parse_pactl(&String::from_utf8_lossy(&o.stdout)),
        _ => Vec::new(),
    }
}

fn parse_pactl(text: &str) -> Vec<OutDevice> {
    let mut out: Vec<OutDevice> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("Sink #") {
            out.push(OutDevice { id: String::new(), name: String::new(), detail: String::new() });
        } else if let (Some(d), Some(v)) = (out.last_mut(), t.strip_prefix("Name: ")) {
            d.id = v.to_string();
            d.detail = v.to_string();
        } else if let (Some(d), Some(v)) = (out.last_mut(), t.strip_prefix("Description: ")) {
            d.name = v.to_string();
        }
    }
    out.retain(|d| !d.id.is_empty());
    for d in &mut out {
        if d.name.is_empty() {
            d.name = d.id.clone();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARDS: &str = " 0 [PCH            ]: HDA-Intel - HDA Intel PCH\n                      HDA Intel PCH at 0xf7f10000 irq 32\n 1 [rPAC           ]: USB-Audio - Arcam rPAC\n                      Arcam rPAC at usb-0000:00:14.0-2, high speed\n";
    const PCM: &str = "00-00: ALC1150 Analog : ALC1150 Analog : playback 1 : capture 1\n00-03: HDMI 0 : HDMI 0 : playback 1\n00-02: ALC1150 Alt Analog : ALC1150 Alt Analog : capture 1\n01-00: USB Audio : USB Audio : playback 1\n";

    #[test]
    fn direct_lists_only_playback_hardware() {
        let d = parse_direct(CARDS, PCM);
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].name, "HDA Intel PCH \u{00B7} ALC1150 Analog");
        assert_eq!(d[1].id, "CARD=PCH,DEV=3");
        assert_eq!(d[2].name, "Arcam rPAC");
        assert_eq!(d[2].id, "CARD=rPAC,DEV=0");
        assert!(d[2].detail.contains("USB-Audio"));
        assert_eq!(pcm_name(Route::Direct, &d[2].id), "hw:CARD=rPAC,DEV=0");
    }

    #[test]
    fn pipewire_dump_sinks() {
        let j = r#"[{"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Sink","node.name":"alsa_output.usb-Arcam_rPAC-00.analog-stereo","node.description":"Arcam rPAC Analog Stereo","device.api":"alsa"}}},
                   {"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Source","node.name":"mic"}}},
                   {"type":"PipeWire:Interface:Device","info":{"props":{}}}]"#;
        let d = parse_pw_dump(j);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].name, "Arcam rPAC Analog Stereo");
        assert_eq!(pcm_name(Route::PipeWire, &d[0].id), "pipewire:NODE=\"alsa_output.usb-Arcam_rPAC-00.analog-stereo\"");
    }

    #[test]
    fn pactl_sinks() {
        let t = "Sink #47\n\tState: SUSPENDED\n\tName: alsa_output.pci-0000_00_1f.3.analog-stereo\n\tDescription: Built-in Audio Analog Stereo\nSink #52\n\tName: alsa_output.usb-Arcam_rPAC-00.analog-stereo\n\tDescription: Arcam rPAC Analog Stereo\n";
        let d = parse_pactl(t);
        assert_eq!(d.len(), 2);
        assert_eq!(d[1].name, "Arcam rPAC Analog Stereo");
        assert_eq!(pcm_name(Route::Pulse, &d[1].id), "pulse:DEVICE=\"alsa_output.usb-Arcam_rPAC-00.analog-stereo\"");
    }
}
