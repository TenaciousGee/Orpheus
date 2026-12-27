// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! DLNA/UPnP media servers (Plex, Emby, MiniDLNA, Synology, Twonky, and
//! Jellyfin with its DLNA plugin) as library sources. Jellyfin is better read
//! through its own API: see [`super::jellyfin`].
//!
//! A server's music is read from its ContentDirectory and stored in the
//! library like any other track: the path is the server's stream URL and the
//! root is `dlna://<device UDN>`, so the tree can show where an album lives.
//! Playback, Sonos streaming, waveforms and visuals then read the URL through
//! [`crate::vfs`].
//!
//! Reading the catalogue: servers that support ContentDirectory Search are
//! asked for every audio item in one paged query. Many don't (Plex among
//! them), so otherwise the browse tree is walked, preferring an "All tracks"
//! or "Albums" view and skipping views that repeat the same songs (genres,
//! years, recently added, playlists, folders…).

use super::upnp::{port_scan, soap, ssdp_search_for, tag, unescape};
use crate::library::Library;
use crate::model::Track;
use anyhow::{anyhow, Result};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

const CDS: &str = "urn:schemas-upnp-org:service:ContentDirectory:1";
const PAGE: u32 = 200;
/// Safety limit for the browse walk.
const MAX_CONTAINERS: usize = 60_000;

/// Library roots of media servers start with this, followed by the server's UDN.
const ROOT_SCHEME: &str = "dlna://";
const UDN_PREFIX: &str = "uuid:";

/// Library root for a server.
pub fn root_for(udn: &str) -> String {
    format!("{ROOT_SCHEME}{}", udn.trim_start_matches(UDN_PREFIX))
}

/// The server UDN in a library root made by [`root_for`].
pub fn udn_of(root: &str) -> &str {
    root.trim_start_matches(ROOT_SCHEME)
}

#[derive(Debug, Clone, Default)]
pub struct MediaServerInfo {
    pub udn: String,
    /// Friendly name, e.g. "Plex Media Server: Den".
    pub name: String,
    pub manufacturer: String,
    pub model: String,
    pub location: String,
    /// ContentDirectory control URL.
    pub control: String,
}

impl MediaServerInfo {
    /// This server's library root.
    pub fn root(&self) -> String {
        root_for(&self.udn)
    }

    /// A short name for the album badge: the product where it's well known
    /// ("Plex", "Jellyfin"), otherwise the server's own name.
    pub fn default_label(&self) -> String {
        // Well-known products by maker or name. (Not by model: MiniDLNA, for
        // one, calls itself "Windows Media Player Sharing" for compatibility.)
        let id = format!("{} {}", self.manufacturer, self.name).to_lowercase();
        for (needle, label) in [
            ("plex", "Plex"),
            ("jellyfin", "Jellyfin"),
            ("emby", "Emby"),
            ("synology", "Synology"),
            ("qnap", "QNAP"),
            ("twonky", "Twonky"),
            ("serviio", "Serviio"),
            ("universal media server", "UMS"),
            ("kodi", "Kodi"),
            ("asset upnp", "Asset"),
        ] {
            if id.contains(needle) {
                return label.into();
            }
        }
        // Otherwise the name the owner gave it ("Attic NAS"), kept short.
        let name = self.name.split([':', '(']).next().map(str::trim).unwrap_or("");
        if name.is_empty() {
            GENERIC_BADGE.into()
        } else if name.chars().count() > MAX_BADGE_CHARS {
            name.chars().take(MAX_BADGE_CHARS - 1).collect::<String>() + "\u{2026}"
        } else {
            name.to_string()
        }
    }
}

/// Well-known media server ports and description paths, for networks where
/// SSDP replies don't get through (firewalls, Wi-Fi isolation, VPNs).
const KNOWN: &[(u16, &str)] = &[(PLEX_DLNA_PORT, "/DeviceDescription.xml"), (MINIDLNA_PORT, "/rootDesc.xml")];
const PLEX_DLNA_PORT: u16 = 32469;
const MINIDLNA_PORT: u16 = 8200;
/// Other servers' usual description paths, tried for "host:port" addresses.
const OTHER_DESCRIPTION_PATHS: &[&str] = &["/description.xml", "/desc.xml", "/dlna/description.xml"];
const DESCRIBE_TIMEOUT_SECS: u64 = 4;
/// Looking for a server that moved: long enough for slow replies.
const LOCATE_WAIT_MS: u64 = 2500;
/// Badges stay short; longer names are cut with an ellipsis.
const MAX_BADGE_CHARS: usize = 16;
/// The badge when a server gives no usable name.
pub const GENERIC_BADGE: &str = "DLNA";

/// Find media servers on the network: SSDP, plus a scan of the local
/// network for Plex's and MiniDLNA's DLNA ports.
pub fn discover(wait: Duration) -> Vec<MediaServerInfo> {
    let scans: Vec<_> = KNOWN.iter().map(|&(port, path)| std::thread::spawn(move || port_scan(port, path))).collect();
    let mut locations =
        ssdp_search_for(wait, &["urn:schemas-upnp-org:device:MediaServer:1", "urn:schemas-upnp-org:service:ContentDirectory:1"]);
    for s in scans {
        locations.extend(s.join().unwrap_or_default());
    }
    let mut out: Vec<MediaServerInfo> = Vec::new();
    for loc in locations {
        match describe(&loc) {
            Ok(s) if !out.iter().any(|o| o.udn == s.udn) => out.push(s),
            Ok(_) => {}
            Err(e) => log::debug!("{loc}: {e:#}"),
        }
    }
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

/// Read a server's description: from its description URL, or from an
/// address typed by the user ("192.168.1.20:32469" or a full URL).
pub fn describe(location: &str) -> Result<MediaServerInfo> {
    let xml = crate::net::lan().get(location).timeout(Duration::from_secs(DESCRIBE_TIMEOUT_SECS)).call()?.into_string()?;
    let base = url::Url::parse(location)?;
    // Use the MediaServer device's block if the description holds several devices.
    let dev = xml.find("device:MediaServer:").map(|i| &xml[xml[..i].rfind("<device>").unwrap_or(0)..]).unwrap_or(&xml);
    let mut control = None;
    let mut rest = dev;
    while let Some(s) = rest.find("<service>") {
        let Some(e) = rest[s..].find("</service>") else { break };
        let block = &rest[s..s + e];
        if let (Some(st), Some(cu)) = (tag(block, "serviceType"), tag(block, "controlURL")) {
            if st.starts_with("urn:schemas-upnp-org:service:ContentDirectory:") {
                control = Some(base.join(cu.trim())?.to_string());
                break;
            }
        }
        rest = &rest[s + e..];
    }
    Ok(MediaServerInfo {
        udn: tag(dev, "UDN").unwrap_or(location).trim().to_string(),
        name: tag(dev, "friendlyName").map(unescape).unwrap_or_else(|| "Media server".into()),
        manufacturer: tag(dev, "manufacturer").map(unescape).unwrap_or_default(),
        model: tag(dev, "modelName").map(unescape).unwrap_or_default(),
        location: location.to_string(),
        control: control.ok_or_else(|| anyhow!("{location} is not a media server (no ContentDirectory)"))?,
    })
}

/// Jellyfin's DLNA plugin publishes its description under the server's id,
/// which `GET /System/Info/Public` gives without a sign-in.
fn jellyfin_plugin_description(addr: &str) -> Result<String> {
    let server = super::jellyfin::probe(addr)?;
    Ok(format!("{}/dlna/{}/description.xml", server.address, server.id))
}

/// Find a server from an address the user typed: "192.168.1.20" (Plex,
/// MiniDLNA and Jellyfin's DLNA plugin are tried), "host:port", or a
/// description URL.
pub fn probe(addr: &str) -> Result<MediaServerInfo> {
    let a = addr.trim().trim_end_matches('/');
    if a.starts_with("http://") || a.starts_with("https://") {
        let u = url::Url::parse(a)?;
        if u.path().len() > 1 {
            return describe(a);
        }
    }
    let host = a.trim_start_matches("http://").trim_start_matches("https://");
    let has_port = host.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok());
    let mut tries: Vec<String> = Vec::new();
    for &(port, path) in KNOWN {
        if has_port {
            tries.push(format!("http://{host}{path}"));
        } else {
            tries.push(format!("http://{host}:{port}{path}"));
        }
    }
    if has_port {
        for p in OTHER_DESCRIPTION_PATHS {
            tries.push(format!("http://{host}{p}"));
        }
    }
    let mut last = anyhow!("no media server found at {a}");
    for t in tries {
        match describe(&t) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    // Last, a Jellyfin server with its DLNA plugin (its path needs the server id).
    match jellyfin_plugin_description(a) {
        Ok(location) => describe(&location).map_err(|e| e.context("Jellyfin was found, but not its DLNA plugin")),
        Err(_) => Err(last),
    }
}

/// Find a server by UDN: at its last known address first, then on the network.
pub fn locate(udn: &str, last_location: &str) -> Option<MediaServerInfo> {
    if !last_location.is_empty() {
        if let Ok(s) = describe(last_location) {
            if s.udn == udn || root_for(&s.udn) == root_for(udn) {
                return Some(s);
            }
        }
    }
    discover(Duration::from_millis(LOCATE_WAIT_MS)).into_iter().find(|s| root_for(&s.udn) == root_for(udn))
}

// ----------------------------------------------------------------------------
// DIDL-Lite

#[derive(Debug, Clone, Default)]
pub struct Item {
    pub url: String,
    pub mime: String,
    pub size: Option<u64>,
    pub duration_ms: u64,
    pub rate: u32,
    pub bits: Option<u32>,
    pub channels: u16,
    /// kbit/s (DLNA reports bytes per second).
    pub bitrate: Option<u32>,
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub genre: String,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub year: Option<i32>,
    pub art: Option<String>,
    pub class: String,
    pub is_ref: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Container {
    pub id: String,
    pub title: String,
    pub class: String,
}

/// One `<res>` element of an item: a way to fetch it.
#[derive(Debug, Default)]
struct Resource {
    /// `protocol:network:mime:extras`, e.g. `http-get:*:audio/flac:DLNA.ORG_CI=0`.
    protocol_info: String,
    attrs: HashMap<String, String>,
    url: String,
}

/// Items default to stereo when the server doesn't say.
const DEFAULT_CHANNELS: u16 = 2;
/// DLNA gives bitrate in bytes per second; Orpheus shows kbit/s.
const BITS_PER_BYTE: u32 = 8;
const BITS_PER_KILOBIT: u32 = 1_000;

/// Parse a DIDL-Lite document (the reply to a ContentDirectory Browse) into
/// containers and playable audio items. A malformed document is logged and
/// whatever was read before the fault is returned.
pub fn parse_didl(xml: &str) -> (Vec<Container>, Vec<Item>) {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    r.config_mut().trim_text(true);
    let mut containers = Vec::new();
    let mut items = Vec::new();
    let mut cur_item: Option<Item> = None;
    let mut cur_cont: Option<Container> = None;
    let mut field = String::new();
    let mut field_role = String::new();
    let mut res: Vec<Resource> = Vec::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let a = xml_attrs(&e);
                field_role = a.get("role").map(|r| r.to_lowercase()).unwrap_or_default();
                match name.as_str() {
                    "item" => {
                        cur_item = Some(Item { is_ref: a.contains_key("refID"), channels: DEFAULT_CHANNELS, ..Default::default() });
                        res.clear();
                    }
                    "container" => cur_cont = Some(Container { id: a.get("id").cloned().unwrap_or_default(), ..Default::default() }),
                    "res" => res.push(Resource {
                        protocol_info: a.get("protocolInfo").cloned().unwrap_or_default(),
                        attrs: a,
                        url: String::new(),
                    }),
                    _ => {}
                }
                field = name;
            }
            Ok(Event::Text(t)) => {
                let v = match t.unescape() {
                    Ok(v) => v.into_owned(),
                    Err(e) => {
                        log::debug!("DIDL: bad text in <{field}>: {e}");
                        continue;
                    }
                };
                if let Some(c) = cur_cont.as_mut().filter(|_| cur_item.is_none()) {
                    match field.as_str() {
                        "dc:title" => c.title = v,
                        "upnp:class" => c.class = v,
                        _ => {}
                    }
                } else if let Some(it) = cur_item.as_mut() {
                    if field == "res" {
                        if let Some(last) = res.last_mut() {
                            last.url = v.trim().to_string();
                        }
                    } else {
                        set_item_field(it, &field, &field_role, v);
                    }
                }
            }
            Ok(Event::End(e)) => {
                match e.name().as_ref() {
                    b"item" => {
                        if let Some(it) = cur_item.take().and_then(|it| finish_item(it, &res)) {
                            items.push(it);
                        }
                    }
                    b"container" => containers.extend(cur_cont.take()),
                    _ => {}
                }
                field.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                log::warn!("DIDL: stopped reading at byte {}: {e}", r.buffer_position());
                break;
            }
            _ => {}
        }
    }
    (containers, items)
}

/// An element's attributes by local name (namespace prefixes dropped).
fn xml_attrs(e: &quick_xml::events::BytesStart) -> HashMap<String, String> {
    e.attributes()
        .flatten()
        .map(|a| {
            let k = String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned();
            let v = a.unescape_value().map(|v| v.into_owned()).unwrap_or_default();
            (k, v)
        })
        .collect()
}

/// Store one DIDL metadata element (`dc:title`, `upnp:artist`...) on an item.
fn set_item_field(it: &mut Item, field: &str, role: &str, v: String) {
    match field {
        "dc:title" => it.title = v,
        "upnp:class" => it.class = v,
        "dc:creator" if it.artist.is_empty() => it.artist = v,
        "upnp:artist" => match role {
            "albumartist" => it.album_artist = v,
            "" | "performer" => it.artist = v,
            _ if it.artist.is_empty() => it.artist = v,
            _ => {}
        },
        "upnp:album" => it.album = v,
        "upnp:genre" if it.genre.is_empty() => it.genre = v,
        "upnp:originalTrackNumber" => it.track_no = v.trim().parse().ok(),
        "upnp:originalDiscNumber" => it.disc_no = v.trim().parse().ok(),
        // Dates are ISO 8601; the year is the first four characters.
        "dc:date" => it.year = v.get(..4).and_then(|y| y.parse().ok()),
        "upnp:albumArtURI" if it.art.is_none() => it.art = Some(v.trim().to_string()),
        _ => {}
    }
}

/// Choose how to fetch an item and fill in its stream details. Returns
/// `None` for anything that isn't playable audio.
fn finish_item(mut it: Item, res: &[Resource]) -> Option<Item> {
    // The original file, not a transcode (DLNA.ORG_CI=1 marks a converted copy).
    let pick = res
        .iter()
        .filter(|r| !r.url.is_empty() && r.protocol_info.contains("audio/"))
        .min_by_key(|r| r.protocol_info.contains("DLNA.ORG_CI=1"));
    if let Some(r) = pick {
        let a = &r.attrs;
        it.url = r.url.clone();
        it.mime = r.protocol_info.split(':').nth(2).unwrap_or("").to_lowercase();
        it.size = a.get("size").and_then(|v| v.parse().ok());
        it.duration_ms = a.get("duration").and_then(|d| crate::util::parse_hms_ms(d)).unwrap_or(0);
        it.rate = a.get("sampleFrequency").and_then(|v| v.parse().ok()).unwrap_or(0);
        it.bits = a.get("bitsPerSample").and_then(|v| v.parse().ok());
        it.channels = a.get("nrAudioChannels").and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_CHANNELS);
        it.bitrate = a.get("bitrate").and_then(|v| v.parse::<u32>().ok()).map(|b| b * BITS_PER_BYTE / BITS_PER_KILOBIT);
    }
    let is_audio = it.class.starts_with("object.item.audioItem") || it.mime.starts_with("audio/");
    (!it.url.is_empty() && is_audio).then_some(it)
}

fn codec_of(it: &Item) -> String {
    let ext = it.url.split(['?', '#']).next().unwrap_or("").rsplit('.').next().unwrap_or("").to_lowercase();
    let m = it.mime.as_str();
    let c = if m.contains("flac") || ext == "flac" {
        "flac"
    } else if m.contains("mpeg") || m.contains("mp3") || ext == "mp3" {
        "mp3"
    } else if m.contains("mp4") || m.contains("m4a") || m.contains("aac") || ext == "m4a" {
        if it.bits.is_some() || ext == "alac" {
            "alac"
        } else {
            "aac"
        }
    } else if m.contains("wav") || m.contains("l16") || ext == "wav" {
        "wav"
    } else if m.contains("aiff") || ext == "aif" || ext == "aiff" {
        "aiff"
    } else if m.contains("opus") || ext == "opus" {
        "opus"
    } else if m.contains("ogg") || m.contains("vorbis") || ext == "ogg" {
        "vorbis"
    } else if m.contains("wavpack") || ext == "wv" {
        "wavpack"
    } else if m.contains("ape") || ext == "ape" {
        "ape"
    } else if m.contains("wma") || ext == "wma" {
        "wma"
    } else {
        "audio"
    };
    c.to_string()
}

impl Item {
    /// The library track for this item.
    pub fn to_track(&self, root: &str) -> Track {
        let codec = codec_of(self);
        let lossy = matches!(codec.as_str(), "mp3" | "aac" | "vorbis" | "opus" | "wma");
        Track {
            path: self.url.clone().into(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            album_artist: self.album_artist.clone(),
            genre: self.genre.clone(),
            year: self.year,
            track_no: self.track_no,
            disc_no: self.disc_no,
            duration_ms: self.duration_ms,
            sample_rate: self.rate,
            bits: self.bits.filter(|_| !lossy),
            channels: self.channels,
            bitrate_kbps: self.bitrate,
            codec,
            mtime: self.size.unwrap_or(0) as i64,
            root: root.to_string(),
            ..Default::default()
        }
    }
}

// ----------------------------------------------------------------------------
// Reading the catalogue

fn result_page(resp: &str) -> Result<(String, u32, u32)> {
    let result = tag(resp, "Result").map(unescape).ok_or_else(|| anyhow!("no Result in reply"))?;
    let returned = tag(resp, "NumberReturned").and_then(|v| v.parse().ok()).unwrap_or(0);
    let total = tag(resp, "TotalMatches").and_then(|v| v.parse().ok()).unwrap_or(0);
    Ok((result, returned, total))
}

fn browse_children(control: &str, id: &str, mut each: impl FnMut(Vec<Container>, Vec<Item>)) -> Result<()> {
    let mut start = 0u32;
    loop {
        let resp = soap(
            control,
            CDS,
            "Browse",
            &[
                ("ObjectID", id.to_string()),
                ("BrowseFlag", "BrowseDirectChildren".into()),
                ("Filter", "*".into()),
                ("StartingIndex", start.to_string()),
                ("RequestedCount", PAGE.to_string()),
                ("SortCriteria", String::new()),
            ],
        )?;
        let (didl, returned, total) = result_page(&resp)?;
        let (c, i) = parse_didl(&didl);
        let got = (c.len() + i.len()) as u32;
        each(c, i);
        start += returned.max(got);
        if returned == 0 && got == 0 || (total > 0 && start >= total) || (total == 0 && got < PAGE) {
            return Ok(());
        }
    }
}

fn search_all(control: &str, progress: &mut dyn FnMut(usize)) -> Result<Vec<Item>> {
    let caps = soap(control, CDS, "GetSearchCapabilities", &[])?;
    let caps = tag(&caps, "SearchCaps").map(unescape).unwrap_or_default();
    if !(caps.contains('*') || caps.contains("upnp:class")) {
        return Err(anyhow!("search not supported"));
    }
    let mut out = Vec::new();
    let mut start = 0u32;
    loop {
        let resp = soap(
            control,
            CDS,
            "Search",
            &[
                ("ContainerID", "0".into()),
                ("SearchCriteria", "upnp:class derivedfrom \"object.item.audioItem\" and @refID exists false".into()),
                ("Filter", "*".into()),
                ("StartingIndex", start.to_string()),
                ("RequestedCount", PAGE.to_string()),
                ("SortCriteria", String::new()),
            ],
        )?;
        let (didl, returned, total) = result_page(&resp)?;
        let (containers, items) = parse_didl(&didl);
        // Some servers answer Search like Browse (containers only): not usable.
        if start == 0 && items.is_empty() && !containers.is_empty() {
            return Err(anyhow!("search returned folders, not songs"));
        }
        let got = (containers.len() + items.len()) as u32;
        out.extend(items);
        progress(out.len());
        start += returned.max(got);
        if got == 0 || (total > 0 && start >= total) {
            break;
        }
    }
    Ok(out)
}

/// Views that list the same songs again in another order.
fn redundant_view(title: &str) -> bool {
    let t = title.to_lowercase();
    const SKIP: &[&str] = &[
        "video",
        "movie",
        "tv show",
        "photo",
        "picture",
        "image",
        "playlist",
        "recent",
        "genre",
        "year",
        "decade",
        "rating",
        "rated",
        "folder",
        "composer",
        "mood",
        "collection",
        "podcast",
        "audiobook",
        "radio",
        "search",
        "most played",
        "last played",
        "favourite",
        "favorite",
        "on deck",
        "shared",
        "channel",
        "conductor",
        "label",
        "studio",
    ];
    SKIP.iter().any(|s| t.contains(s))
}

fn preferred_view(cs: &[Container]) -> Option<Vec<Container>> {
    let find = |names: &[&str]| cs.iter().find(|c| names.iter().any(|n| c.title.trim().eq_ignore_ascii_case(n))).cloned();
    find(&["All Tracks", "All Music", "All Songs", "Songs", "Tracks", "All Audio", "Music Tracks", "All"])
        .or_else(|| find(&["Albums", "All Albums", "Album"]))
        .or_else(|| find(&["Artists", "All Artists", "Album Artists", "Artist"]))
        .map(|c| vec![c])
}

fn browse_all(control: &str, progress: &mut dyn FnMut(usize)) -> Result<Vec<Item>> {
    let mut out: Vec<Item> = Vec::new();
    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut visited: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<(String, usize)> = VecDeque::from([("0".to_string(), 0)]);
    while let Some((id, depth)) = queue.pop_front() {
        if !visited.insert(id.clone()) || visited.len() > MAX_CONTAINERS {
            continue;
        }
        let mut children: Vec<Container> = Vec::new();
        let r = browse_children(control, &id, |c, items| {
            children.extend(c);
            for it in items {
                if !it.is_ref && seen_urls.insert(it.url.clone()) {
                    out.push(it);
                }
            }
        });
        if let Err(e) = r {
            if depth == 0 {
                return Err(e);
            }
            log::debug!("browse {id}: {e:#}");
            continue;
        }
        progress(out.len());
        // Near the top the containers are views ("Music", "Albums", "Genre"…):
        // pick the one that holds every song once. Deeper down they're real
        // artists and albums, whatever their names.
        let is_view = |c: &Container| !c.class.contains("album") && !c.class.contains("person") && !c.class.contains("genre");
        let next: Vec<Container> = if depth <= 3 && children.iter().all(is_view) {
            let useful: Vec<Container> = children.iter().filter(|c| !redundant_view(&c.title)).cloned().collect();
            preferred_view(&useful).unwrap_or(useful)
        } else {
            children.into_iter().filter(|c| !c.class.contains("genre") && !c.class.contains("playlist")).collect()
        };
        for c in next {
            queue.push_back((c.id, depth + 1));
        }
    }
    Ok(out)
}

/// Every audio item a server offers.
pub fn catalogue(server: &MediaServerInfo, progress: &mut dyn FnMut(usize)) -> Result<Vec<Item>> {
    match search_all(&server.control, progress) {
        Ok(v) if !v.is_empty() => return Ok(v),
        Ok(_) => log::info!("{}: search found nothing; browsing instead", server.name),
        Err(e) => log::info!("{}: {e:#}; browsing instead", server.name),
    }
    browse_all(&server.control, progress)
}

fn origin(u: &str) -> Option<String> {
    let p = url::Url::parse(u).ok()?;
    Some(format!("{}://{}:{}", p.scheme(), p.host_str()?, p.port_or_known_default()?))
}

/// Bring the library up to date with one server. Returns the number of songs.
pub fn sync(lib: &mut Library, server: &MediaServerInfo, progress: &mut dyn FnMut(usize)) -> Result<usize> {
    let root = server.root();
    let items = catalogue(server, progress)?;
    let tracks: Vec<Track> = items.iter().map(|i| i.to_track(&root)).collect();

    // If the server's address changed (new IP or port), move the existing
    // songs across, keeping their ratings, play counts and playlists.
    if let Some(new_origin) = tracks.first().and_then(|t| origin(&t.path.to_string_lossy())) {
        let old: Option<String> = lib
            .conn
            .query_row("SELECT path FROM tracks WHERE root=?1 LIMIT 1", [&root], |r| r.get(0))
            .ok()
            .and_then(|p: String| origin(&p));
        if let Some(old) = old.filter(|o| *o != new_origin) {
            log::info!("{}: moved from {old} to {new_origin}", server.name);
            lib.conn.execute(
                "UPDATE OR IGNORE tracks SET path = ?2 || substr(path, length(?1) + 1) WHERE root=?3 AND substr(path, 1, length(?1)) = ?1",
                rusqlite::params![old, new_origin, root],
            )?;
        }
    }

    lib.replace_source_tracks(&root, &tracks)?;

    // Album covers, once per album.
    let mut done: HashSet<(String, String)> = HashSet::new();
    for (it, t) in items.iter().zip(&tracks) {
        if let Some(art) = &it.art {
            if done.insert((t.group_artist().to_lowercase(), t.album.to_lowercase())) {
                if let Err(e) = super::artwork::cache_remote(t.group_artist(), &t.album, art) {
                    log::info!("{}: cover for {}: {e:#}", server.name, t.album);
                }
            }
        }
    }
    Ok(tracks.len())
}

/// Hide a server's songs while it can't be reached.
pub fn mark_offline(lib: &Library, root: &str) -> anyhow::Result<()> {
    lib.conn.execute("UPDATE tracks SET present=0 WHERE root=?1", [root])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIDL: &str = r#"<DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/">
<container id="7" parentID="1" childCount="3"><dc:title>Albums</dc:title><upnp:class>object.container</upnp:class></container>
<item id="42" parentID="9"><dc:title>Slow &amp; Low</dc:title><dc:creator>Ana Ruiz</dc:creator>
<upnp:artist role="AlbumArtist">Various Artists</upnp:artist><upnp:album>Night Moves</upnp:album><upnp:genre>Jazz</upnp:genre>
<upnp:originalTrackNumber>4</upnp:originalTrackNumber><dc:date>2019-05-01</dc:date>
<upnp:albumArtURI>http://10.0.0.5:32469/art/9.jpg</upnp:albumArtURI><upnp:class>object.item.audioItem.musicTrack</upnp:class>
<res protocolInfo="http-get:*:audio/mpeg:DLNA.ORG_PN=MP3;DLNA.ORG_CI=1" bitrate="40000">http://10.0.0.5:32469/t/42.mp3</res>
<res protocolInfo="http-get:*:audio/x-flac:*" size="31000000" duration="0:04:05.500" bitrate="110250" sampleFrequency="96000" bitsPerSample="24" nrAudioChannels="2">http://10.0.0.5:32469/object/abc/file.flac</res>
</item>
<item id="43" parentID="9" refID="42"><dc:title>Ref</dc:title><upnp:class>object.item.audioItem.musicTrack</upnp:class><res protocolInfo="http-get:*:audio/x-flac:*">http://x/r.flac</res></item>
</DIDL-Lite>"#;

    #[test]
    fn didl_items_pick_the_original_file() {
        let (c, items) = parse_didl(DIDL);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].title, "Albums");
        assert_eq!(items.len(), 2);
        let it = &items[0];
        assert_eq!(it.title, "Slow & Low");
        assert_eq!(it.artist, "Ana Ruiz");
        assert_eq!(it.album_artist, "Various Artists");
        assert_eq!(it.url, "http://10.0.0.5:32469/object/abc/file.flac");
        assert_eq!(it.duration_ms, 245_500);
        assert_eq!((it.rate, it.bits, it.track_no, it.year), (96_000, Some(24), Some(4), Some(2019)));
        assert_eq!(it.bitrate, Some(882));
        assert!(items[1].is_ref);
        let t = it.to_track("dlna://abc");
        assert_eq!((t.codec.as_str(), t.root.as_str()), ("flac", "dlna://abc"));
    }

    /// Needs media servers on the network (ORPHEUS_DLNA_TEST=1); see the
    /// fake servers used in development.
    #[test]
    #[ignore]
    fn live_servers_discover_catalogue_and_play() {
        if std::env::var("ORPHEUS_DLNA_TEST").is_err() {
            return;
        }
        let mut servers = discover(Duration::from_millis(1500));
        // (SSDP multicast doesn't loop back in some sandboxes: add by address too.)
        for a in std::env::var("ORPHEUS_DLNA_TEST").unwrap().split_whitespace().filter(|a| a.contains('.')) {
            if let Ok(s) = probe(a) {
                if !servers.iter().any(|o| o.udn == s.udn) {
                    servers.push(s);
                }
            }
        }
        eprintln!("found: {:?}", servers.iter().map(|s| (&s.name, s.default_label())).collect::<Vec<_>>());
        let plex = servers.iter().find(|s| s.default_label() == "Plex").expect("plex");
        let mut n = 0;
        let items = catalogue(plex, &mut |c| n = c).expect("browse");
        eprintln!("plex: {} songs: {:?}", items.len(), items.iter().map(|i| &i.title).collect::<Vec<_>>());
        assert_eq!(items.len(), 9, "each song once, despite the extra views");
        let mini = servers.iter().find(|s| s.name == "Attic NAS").expect("mini");
        assert_eq!(catalogue(mini, &mut |_| {}).expect("search").len(), 3);
        let t = items[0].to_track(&plex.root());
        let mut d = crate::audio::decoder::Decoder::open(&t.path, 0, None).expect("open stream");
        assert!(d.next_block().unwrap().is_some());
        d.seek_ms(15_000).expect("seek");
        assert!(d.next_block().unwrap().is_some());
        let again = locate(&plex.udn, &plex.location).expect("locate");
        assert_eq!(again.control, plex.control);
    }

    #[test]
    fn labels_and_views() {
        let s = MediaServerInfo { name: "Plex Media Server: Den".into(), manufacturer: "Plex, Inc.".into(), ..Default::default() };
        assert_eq!(s.default_label(), "Plex");
        let s = MediaServerInfo { name: "Attic NAS".into(), model: "Windows Media Player Sharing".into(), ..Default::default() };
        assert_eq!(s.default_label(), "Attic NAS");
        assert!(redundant_view("Recently Added"));
        assert!(redundant_view("By Genre"));
        assert!(!redundant_view("Albums"));
        let v = vec![
            Container { id: "1".into(), title: "Artists".into(), ..Default::default() },
            Container { id: "2".into(), title: "Albums".into(), ..Default::default() },
        ];
        assert_eq!(preferred_view(&v).unwrap()[0].id, "2");
        assert_eq!(origin("http://10.0.0.5:32469/a/b.flac").unwrap(), "http://10.0.0.5:32469");
    }
}
