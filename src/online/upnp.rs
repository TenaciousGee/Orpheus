// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Network renderers: Sonos and any UPnP/DLNA MediaRenderer.
//!
//! Discovery uses three independent methods, because each fails on some
//! networks:
//! * SSDP M-SEARCH sent from *every* IPv4 interface (multicast otherwise
//!   leaves through whichever interface the kernel picks: Docker, VPN, VM...);
//! * a TCP scan of the local /24 for Sonos' port 1400 (works even when a
//!   desktop firewall drops the unicast SSDP replies);
//! * players added by IP address in Settings.
//!
//! Sonos players are grouped into rooms via ZoneGroupTopology, and commands
//! go to each group's coordinator. A small HTTP server exposes tracks; formats
//! the player can decode are served byte-for-byte with Range support, and
//! everything else (CUE tracks, WavPack/APE/Opus, hi-res beyond the player's
//! limits) is decoded and streamed as 16-bit WAV.

use crate::audio::decoder::{Decoder, StreamSpec};
use crate::model::{Track, TrackId};
use anyhow::{anyhow, Context, Result};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};

const AVT: &str = "urn:schemas-upnp-org:service:AVTransport:1";
const RC: &str = "urn:schemas-upnp-org:service:RenderingControl:1";
const GRC: &str = "urn:schemas-upnp-org:service:GroupRenderingControl:1";
const ZGT: &str = "urn:schemas-upnp-org:service:ZoneGroupTopology:1";

#[derive(Debug, Clone, PartialEq)]
pub struct Renderer {
    pub name: String,
    pub model: String,
    pub udn: String,
    pub ip: IpAddr,
    pub avtransport: String,
    pub rendering: Option<String>,
    pub is_sonos: bool,
    /// Sonos group volume control (on the coordinator), if this is a Sonos room/group.
    pub group_rendering: Option<String>,
    /// Highest bit depth / sample rate sent without transcoding.
    pub max_bits: u32,
    pub max_rate: u32,
    pub location: String,
}

impl Renderer {
    pub fn label(&self) -> String {
        if self.is_sonos {
            format!("Sonos: {}", self.name)
        } else if self.model.is_empty() {
            format!("UPnP: {}", self.name)
        } else {
            format!("UPnP: {} ({})", self.name, self.model)
        }
    }
}

pub(crate) fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let s = xml.find(&open)? + open.len();
    let e = xml[s..].find(&close)? + s;
    Some(xml[s..e].trim())
}

fn attr(el: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let s = el.find(&key)? + key.len();
    let e = el[s..].find('"')? + s;
    Some(unescape(&el[s..e]))
}

pub(crate) fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// Non-loopback IPv4 interface addresses with their netmasks.
fn ipv4_interfaces() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) if !v4.ip.is_link_local() => Some((v4.ip, v4.netmask)),
            _ => None,
        })
        .collect()
}

fn ssdp_search(wait: Duration) -> Vec<String> {
    ssdp_search_for(wait, &["urn:schemas-upnp-org:device:ZonePlayer:1", "urn:schemas-upnp-org:device:MediaRenderer:1"])
}

/// Description URLs of devices answering an M-SEARCH for any of `targets`.
pub(crate) fn ssdp_search_for(wait: Duration, targets: &[&str]) -> Vec<String> {
    use socket2::{Domain, Protocol, Socket, Type};
    let mut socks = Vec::new();
    for (ip, _) in ipv4_interfaces() {
        let Ok(s) = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)) else { continue };
        if s.bind(&SocketAddrV4::new(ip, 0).into()).is_err() {
            continue;
        }
        let _ = s.set_multicast_if_v4(&ip);
        let _ = s.set_multicast_ttl_v4(4);
        let sock: UdpSocket = s.into();
        let _ = sock.set_read_timeout(Some(Duration::from_millis(100)));
        socks.push(sock);
    }
    if socks.is_empty() {
        if let Ok(s) = UdpSocket::bind("0.0.0.0:0") {
            let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
            socks.push(s);
        }
    }
    let send = |socks: &[UdpSocket]| {
        for sock in socks {
            for st in targets {
                let msg =
                    format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {st}\r\n\r\n");
                let _ = sock.send_to(msg.as_bytes(), "239.255.255.250:1900");
            }
        }
    };
    send(&socks);
    let mut locations = Vec::new();
    let t = Instant::now();
    let mut resent = false;
    let mut buf = [0u8; 2048];
    while t.elapsed() < wait {
        if !resent && t.elapsed() > wait / 3 {
            send(&socks); // UDP is lossy: ask twice
            resent = true;
        }
        for sock in &socks {
            while let Ok((n, _)) = sock.recv_from(&mut buf) {
                let s = String::from_utf8_lossy(&buf[..n]);
                for line in s.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("location") {
                            let v = v.trim().to_string();
                            if !locations.contains(&v) {
                                locations.push(v);
                            }
                        }
                    }
                }
            }
        }
    }
    locations
}

fn private(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1])
}

/// Probe every host on the local /24 networks for Sonos (TCP 1400).
fn sonos_port_scan() -> Vec<String> {
    port_scan(1400, "/xml/device_description.xml")
}

/// Description URLs (`http://host:port{path}`) for every host on the local
/// /24 networks with `port` open.
pub(crate) fn port_scan(port: u16, path: &'static str) -> Vec<String> {
    let mut targets = Vec::new();
    for (ip, _) in ipv4_interfaces() {
        if !private(ip) {
            continue;
        }
        let o = ip.octets();
        for h in 1..255u8 {
            let t = Ipv4Addr::new(o[0], o[1], o[2], h);
            if t != ip {
                targets.push(t);
            }
        }
    }
    targets.sort();
    targets.dedup();
    let found = Arc::new(Mutex::new(Vec::new()));
    let chunks: Vec<Vec<Ipv4Addr>> = targets.chunks(8).map(|c| c.to_vec()).collect();
    let mut handles = Vec::new();
    for chunk in chunks {
        let found = found.clone();
        handles.push(std::thread::spawn(move || {
            for ip in chunk {
                let addr = SocketAddr::new(IpAddr::V4(ip), port);
                if TcpStream::connect_timeout(&addr, Duration::from_millis(350)).is_ok() {
                    found.lock().push(format!("http://{ip}:{port}{path}"));
                }
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    let v = found.lock().clone();
    v
}

/// Find a player by address: "192.168.1.20", "192.168.1.20:1400", or a
/// full device-description URL for other UPnP renderers.
pub fn probe(addr: &str) -> Result<Vec<Renderer>> {
    let a = addr.trim();
    let loc = if a.starts_with("http://") || a.starts_with("https://") {
        a.to_string()
    } else if a.contains(':') {
        format!("http://{a}/xml/device_description.xml")
    } else {
        format!("http://{a}:1400/xml/device_description.xml")
    };
    let r = describe(&loc).with_context(|| format!("no UPnP player answered at {loc}"))?;
    if r.is_sonos {
        if let Ok(rooms) = sonos_rooms(&r) {
            if !rooms.is_empty() {
                return Ok(rooms);
            }
        }
    }
    Ok(vec![r])
}

/// Discover renderers. `extra` are user-added addresses.
pub fn discover(wait: Duration, extra: &[String]) -> Vec<Renderer> {
    let scan = std::thread::spawn(sonos_port_scan);
    let mut locations = ssdp_search(wait);
    for l in scan.join().unwrap_or_default() {
        if !locations.contains(&l) {
            locations.push(l);
        }
    }
    let mut devices: Vec<Renderer> = Vec::new();
    for loc in &locations {
        match describe(loc) {
            Ok(r) if !devices.iter().any(|o| o.udn == r.udn) => devices.push(r),
            Ok(_) => {}
            Err(e) => log::debug!("{loc}: {e:#}"),
        }
    }
    for e in extra {
        match probe(e) {
            Ok(v) => {
                for r in v {
                    if !devices.iter().any(|o| o.udn == r.udn) {
                        devices.push(r);
                    }
                }
            }
            Err(err) => log::info!("player {e}: {err:#}"),
        }
    }
    // Replace individual Sonos players by rooms/groups.
    let mut out: Vec<Renderer> = devices.iter().filter(|r| !r.is_sonos).cloned().collect();
    if let Some(first) = devices.iter().find(|r| r.is_sonos && !r.udn.contains("group:")) {
        match sonos_rooms(first) {
            Ok(rooms) if !rooms.is_empty() => out.extend(rooms),
            _ => out.extend(devices.iter().filter(|r| r.is_sonos).cloned()),
        }
    }
    out.extend(
        devices.iter().filter(|r| r.udn.contains("group:")).filter(|r| !out.iter().any(|o| o.udn == r.udn)).cloned().collect::<Vec<_>>(),
    );
    out.sort_by(|a, b| (!a.is_sonos, a.name.to_lowercase()).cmp(&(!b.is_sonos, b.name.to_lowercase())));
    log::info!("network players: {}", out.iter().map(|r| r.label()).collect::<Vec<_>>().join(", "));
    out
}

fn describe(location: &str) -> Result<Renderer> {
    let base = url::Url::parse(location)?;
    let xml = ureq::get(location).timeout(Duration::from_secs(3)).call()?.into_string()?;
    let name = tag(&xml, "roomName").or_else(|| tag(&xml, "friendlyName")).map(unescape).unwrap_or_else(|| "Renderer".into());
    let model = tag(&xml, "modelName").map(unescape).unwrap_or_default();
    let manufacturer = tag(&xml, "manufacturer").unwrap_or("").to_string();
    let udn = tag(&xml, "UDN").unwrap_or(location).to_string();
    let mut avt = None;
    let mut rc = None;
    let mut grc = None;
    let mut rest = xml.as_str();
    while let Some(s) = rest.find("<service>") {
        let Some(e) = rest[s..].find("</service>") else { break };
        let block = &rest[s..s + e];
        if let (Some(st), Some(cu)) = (tag(block, "serviceType"), tag(block, "controlURL")) {
            let abs = base.join(cu)?.to_string();
            if st.starts_with("urn:schemas-upnp-org:service:AVTransport:") {
                avt = Some(abs);
            } else if st.starts_with("urn:schemas-upnp-org:service:RenderingControl:") && rc.is_none() {
                rc = Some(abs);
            } else if st.starts_with("urn:schemas-upnp-org:service:GroupRenderingControl:") {
                grc = Some(abs);
            }
        }
        rest = &rest[s + e..];
    }
    let ip: IpAddr = base.host_str().ok_or_else(|| anyhow!("no host"))?.parse()?;
    let is_sonos = manufacturer.to_lowercase().contains("sonos");
    // Sonos S2 (app version 12+) plays 24-bit FLAC up to 48 kHz; S1 players
    // (e.g. Connect, Connect:Amp on S1) only 16-bit. Unknown: assume 16-bit.
    let s2 = tag(&xml, "displayVersion").and_then(|v| v.split('.').next()?.parse::<u32>().ok()).map(|m| m >= 12).unwrap_or(false);
    Ok(Renderer {
        name,
        model,
        udn,
        ip,
        avtransport: avt.ok_or_else(|| anyhow!("no AVTransport service"))?,
        rendering: rc,
        is_sonos,
        group_rendering: grc,
        max_bits: if !is_sonos || s2 { 24 } else { 16 },
        max_rate: if is_sonos { 48_000 } else { 192_000 },
        location: location.to_string(),
    })
}

/// Sonos rooms and groups from ZoneGroupTopology, controlled via each group's coordinator.
fn sonos_rooms(any: &Renderer) -> Result<Vec<Renderer>> {
    let url = format!("http://{}:1400/ZoneGroupTopology/Control", any.ip);
    let resp = soap(&url, ZGT, "GetZoneGroupState", &[])?;
    let state = unescape(tag(&resp, "ZoneGroupState").ok_or_else(|| anyhow!("no ZoneGroupState"))?);
    let mut out = Vec::new();
    let mut rest = state.as_str();
    while let Some(s) = rest.find("<ZoneGroup ") {
        let e = rest[s..].find("</ZoneGroup>").map(|e| s + e).unwrap_or(rest.len());
        let group = &rest[s..e];
        rest = &rest[e..];
        let head_end = group.find('>').unwrap_or(group.len());
        let coordinator = attr(&group[..head_end], "Coordinator").unwrap_or_default();
        let mut members: Vec<(String, String, String)> = Vec::new(); // uuid, room, location
        let mut m = group;
        while let Some(ms) = m.find("<ZoneGroupMember ") {
            let me = m[ms..].find('>').map(|x| ms + x).unwrap_or(m.len());
            let el = &m[ms..me];
            m = &m[me..];
            if attr(el, "Invisible").as_deref() == Some("1") {
                continue; // surrounds, subs, bonded satellites
            }
            if let (Some(u), Some(z), Some(l)) = (attr(el, "UUID"), attr(el, "ZoneName"), attr(el, "Location")) {
                if !members.iter().any(|x| x.1 == z) {
                    members.push((u, z, l));
                }
            }
        }
        let Some(coord) = members.iter().find(|x| x.0 == coordinator).or(members.first()).cloned() else { continue };
        let mut r = match describe(&coord.2) {
            Ok(r) => r,
            Err(e) => {
                log::debug!("sonos {}: {e:#}", coord.1);
                continue;
            }
        };
        let mut rooms: Vec<String> = members.iter().map(|x| x.1.clone()).collect();
        rooms.sort_by_key(|z| (*z != coord.1, z.clone()));
        r.name = rooms.join(" + ");
        if members.len() > 1 {
            r.udn = format!("group:{}", coordinator);
        }
        out.push(r);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Sonos rooms: grouping and per-room volume

/// One Sonos room (a visible zone player) and the group it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct SonosRoom {
    pub uuid: String,
    pub name: String,
    pub ip: String,
    /// UUID of the coordinator of the group this room is in (itself when alone).
    pub coordinator: String,
    /// Room volume 0..100, if it could be read.
    pub volume: Option<u8>,
}

impl SonosRoom {
    fn base(&self) -> String {
        format!("http://{}:1400", self.ip)
    }
}

/// The Sonos UUID behind a renderer ("uuid:RINCON_…" or "group:RINCON_…").
pub fn sonos_uuid(r: &Renderer) -> String {
    r.udn.trim_start_matches("group:").trim_start_matches("uuid:").split("::").next().unwrap_or("").to_string()
}

/// Every room in the household, with its group and volume.
pub fn sonos_topology(any_ip: IpAddr) -> Result<Vec<SonosRoom>> {
    let url = format!("http://{any_ip}:1400/ZoneGroupTopology/Control");
    let resp = soap(&url, ZGT, "GetZoneGroupState", &[])?;
    let state = unescape(tag(&resp, "ZoneGroupState").ok_or_else(|| anyhow!("no ZoneGroupState"))?);
    let mut rooms: Vec<SonosRoom> = Vec::new();
    let mut rest = state.as_str();
    while let Some(s) = rest.find("<ZoneGroup ") {
        let e = rest[s..].find("</ZoneGroup>").map(|e| s + e).unwrap_or(rest.len());
        let group = &rest[s..e];
        rest = &rest[e..];
        let head_end = group.find('>').unwrap_or(group.len());
        let coordinator = attr(&group[..head_end], "Coordinator").unwrap_or_default();
        let mut m = group;
        while let Some(ms) = m.find("<ZoneGroupMember ") {
            let me = m[ms..].find('>').map(|x| ms + x).unwrap_or(m.len());
            let el = &m[ms..me];
            m = &m[me..];
            if attr(el, "Invisible").as_deref() == Some("1") {
                continue;
            }
            let (Some(uuid), Some(name), Some(loc)) = (attr(el, "UUID"), attr(el, "ZoneName"), attr(el, "Location")) else { continue };
            let ip = url::Url::parse(&loc).ok().and_then(|u| u.host_str().map(|h| h.to_string())).unwrap_or_default();
            if rooms.iter().any(|r| r.uuid == uuid) {
                continue;
            }
            rooms.push(SonosRoom { uuid, name, ip, coordinator: coordinator.clone(), volume: None });
        }
    }
    // Volumes, read in parallel (a slow room shouldn't hold up the rest).
    let handles: Vec<_> = rooms
        .iter()
        .map(|r| {
            let url = format!("{}/MediaRenderer/RenderingControl/Control", r.base());
            std::thread::spawn(move || {
                soap(&url, RC, "GetVolume", &[("InstanceID", "0".into()), ("Channel", "Master".into())])
                    .ok()
                    .and_then(|x| tag(&x, "CurrentVolume").and_then(|v| v.trim().parse::<u8>().ok()))
            })
        })
        .collect();
    for (r, h) in rooms.iter_mut().zip(handles) {
        r.volume = h.join().ok().flatten();
    }
    rooms.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(rooms)
}

/// Add a room to the group led by `coordinator` (it plays what that group plays).
pub fn sonos_join(room: &SonosRoom, coordinator: &str) -> Result<()> {
    let url = format!("{}/MediaRenderer/AVTransport/Control", room.base());
    soap(
        &url,
        AVT,
        "SetAVTransportURI",
        &[("InstanceID", "0".into()), ("CurrentURI", format!("x-rincon:{coordinator}")), ("CurrentURIMetaData", String::new())],
    )?;
    Ok(())
}

/// Take a room out of its group, so it stands alone (and stops playing the group's music).
pub fn sonos_leave(room: &SonosRoom) -> Result<()> {
    let url = format!("{}/MediaRenderer/AVTransport/Control", room.base());
    soap(&url, AVT, "BecomeCoordinatorOfStandaloneGroup", &[("InstanceID", "0".into())])?;
    Ok(())
}

pub fn sonos_set_room_volume(room: &SonosRoom, v: u8) -> Result<()> {
    let url = format!("{}/MediaRenderer/RenderingControl/Control", room.base());
    soap(&url, RC, "SetVolume", &[("InstanceID", "0".into()), ("Channel", "Master".into()), ("DesiredVolume", v.min(100).to_string())])?;
    Ok(())
}

pub(crate) fn soap(url: &str, service: &str, action: &str, args: &[(&str, String)]) -> Result<String> {
    let mut body = String::new();
    for (k, v) in args {
        body.push_str(&format!("<{k}>{}</{k}>", escape(v)));
    }
    let env = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{service}\">{body}</u:{action}></s:Body></s:Envelope>"
    );
    let r = ureq::post(url)
        .timeout(Duration::from_secs(5))
        .set("Content-Type", "text/xml; charset=\"utf-8\"")
        .set("SOAPACTION", &format!("\"{service}#{action}\""))
        .send_string(&env);
    match r {
        Ok(resp) => Ok(resp.into_string()?),
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            let upnp = tag(&body, "errorCode").map(|c| format!(" (UPnP error {c})")).unwrap_or_default();
            Err(anyhow!("{action} failed: HTTP {code}{upnp}"))
        }
        Err(e) => Err(e.into()),
    }
}

fn hms(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

fn parse_hms(s: &str) -> u64 {
    let parts: Vec<f64> = s.split(':').filter_map(|p| p.parse().ok()).collect();
    match parts.as_slice() {
        [h, m, s] => ((h * 3600.0 + m * 60.0 + s) * 1000.0) as u64,
        [m, s] => ((m * 60.0 + s) * 1000.0) as u64,
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// Media server

#[derive(Clone, Copy, Debug)]
pub struct Profile {
    pub max_bits: u32,
    pub max_rate: u32,
}

pub struct MediaServer {
    pub port: u16,
    tracks: Arc<Mutex<HashMap<TrackId, (Track, Profile)>>>,
}

fn native_ok(t: &Track, p: Profile) -> bool {
    t.cue_index.is_none()
        && t.sample_rate <= p.max_rate
        && t.bits.unwrap_or(16) <= p.max_bits
        && matches!(t.codec.as_str(), "flac" | "mp3" | "aac" | "alac" | "vorbis" | "wav" | "aiff")
}

fn mime(t: &Track) -> &'static str {
    match t.codec.as_str() {
        "flac" => "audio/flac",
        "mp3" => "audio/mpeg",
        "aac" | "alac" => "audio/mp4",
        "vorbis" => "audio/ogg",
        "aiff" => "audio/aiff",
        _ => "audio/wav",
    }
}

impl MediaServer {
    pub fn start(port: u16) -> Result<MediaServer> {
        let server = tiny_http::Server::http(("0.0.0.0", port))
            .or_else(|_| tiny_http::Server::http(("0.0.0.0", 0)))
            .map_err(|e| anyhow!("http server: {e}"))?;
        let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(port);
        let tracks: Arc<Mutex<HashMap<TrackId, (Track, Profile)>>> = Arc::default();
        let tr = tracks.clone();
        std::thread::Builder::new().name("orpheus-http".into()).spawn(move || {
            for req in server.incoming_requests() {
                let tr = tr.clone();
                std::thread::spawn(move || {
                    if let Err(e) = serve(req, &tr) {
                        log::debug!("http: {e:#}");
                    }
                });
            }
        })?;
        Ok(MediaServer { port, tracks })
    }

    /// Register a track and return its URL as seen from `local_ip`, plus the
    /// MIME type it will be served as.
    pub fn publish(&self, t: &Track, local_ip: IpAddr, p: Profile) -> (String, &'static str) {
        self.tracks.lock().insert(t.id, (t.clone(), p));
        let native = native_ok(t, p);
        let ext = if native { t.path.extension().and_then(|e| e.to_str()).unwrap_or("bin").to_string() } else { "wav".into() };
        (format!("http://{}:{}/t/{}.{}", local_ip, self.port, t.id, ext), if native { mime(t) } else { "audio/wav" })
    }
}

fn serve(req: tiny_http::Request, tracks: &Mutex<HashMap<TrackId, (Track, Profile)>>) -> Result<()> {
    let url = req.url().to_string();
    let id: TrackId =
        url.trim_start_matches("/t/").split('.').next().and_then(|s| s.parse().ok()).ok_or_else(|| anyhow!("bad url {url}"))?;
    let Some((t, profile)) = tracks.lock().get(&id).cloned() else {
        req.respond(tiny_http::Response::empty(404))?;
        return Ok(());
    };
    let hdr = |k: &str, v: &str| tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap();
    if native_ok(&t, profile) {
        // Local file, SMB share or media server alike.
        let mut f = crate::vfs::open(&t.path)?;
        let len = f.len().ok_or_else(|| anyhow!("unknown length"))?;
        let range = parse_range(req.headers(), len);
        let mut headers = vec![hdr("Content-Type", mime(&t)), hdr("Accept-Ranges", "bytes"), hdr("transferMode.dlna.org", "Streaming")];
        if let Some((a, b)) = range {
            use std::io::Seek;
            f.seek(std::io::SeekFrom::Start(a))?;
            headers.push(hdr("Content-Range", &format!("bytes {a}-{b}/{len}")));
            let n = b - a + 1;
            req.respond(
                tiny_http::Response::new(tiny_http::StatusCode(206), headers, f.take(n), Some(n as usize), None)
                    .with_chunked_threshold(usize::MAX),
            )?;
        } else {
            req.respond(
                tiny_http::Response::new(tiny_http::StatusCode(200), headers, f, Some(len as usize), None)
                    .with_chunked_threshold(usize::MAX),
            )?;
        }
        return Ok(());
    }
    // Transcode to 16-bit WAV.
    let mut stream = WavStream::new(&t)?;
    let len = stream.total_len() as u64;
    let range = parse_range(req.headers(), len);
    let headers = vec![hdr("Content-Type", "audio/wav"), hdr("Accept-Ranges", "bytes"), hdr("transferMode.dlna.org", "Streaming")];
    // Players seek within a WAV by asking for a byte range: start decoding at
    // the matching time, so the player gets exactly the bytes it expects.
    // (Without this a seek on the speaker could end the track.)
    if let Some((a, b)) = range {
        stream.start_at(a)?;
        let n = b - a + 1;
        let mut headers = headers;
        headers.push(hdr("Content-Range", &format!("bytes {a}-{b}/{len}")));
        req.respond(
            tiny_http::Response::new(tiny_http::StatusCode(206), headers, stream.take(n), Some(n as usize), None)
                .with_chunked_threshold(usize::MAX),
        )?;
        return Ok(());
    }
    // Sonos wants a Content-Length rather than chunked transfer.
    req.respond(
        tiny_http::Response::new(tiny_http::StatusCode(200), headers, stream, Some(len as usize), None).with_chunked_threshold(usize::MAX),
    )?;
    Ok(())
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a.max(1)
    } else {
        gcd(b, a % b)
    }
}

/// A `Range: bytes=a-b` request header, clamped to the resource length.
fn parse_range(headers: &[tiny_http::Header], len: u64) -> Option<(u64, u64)> {
    let h = headers.iter().find(|h| h.field.equiv("Range"))?;
    parse_range_value(h.value.as_str(), len)
}

fn parse_range_value(v: &str, len: u64) -> Option<(u64, u64)> {
    let v = v.trim().strip_prefix("bytes=")?;
    let (a, b) = v.split(',').next()?.split_once('-')?;
    if len == 0 {
        return None;
    }
    let (a, b) = if a.trim().is_empty() {
        // Suffix form: the last N bytes.
        let n: u64 = b.trim().parse().ok()?;
        (len.saturating_sub(n), len - 1)
    } else {
        (a.trim().parse().ok()?, b.trim().parse().unwrap_or(len - 1).min(len - 1))
    };
    (a <= b && a < len).then_some((a, b))
}

/// Decodes a track into a 16-bit WAV byte stream (resampled to ≤48 kHz).
struct WavStream {
    dec: Decoder,
    resampler: Option<crate::audio::resample::Resampler>,
    out_spec: StreamSpec,
    header: Vec<u8>,
    buf: Vec<u8>,
    pos: usize,
    data_len: u32,
    sent: u32,
    rng: u32,
}

impl WavStream {
    fn new(t: &Track) -> Result<WavStream> {
        let dec = Decoder::open(&t.path, t.start_ms, t.end_ms).context("open for streaming")?;
        let spec = dec.spec();
        let out_rate = if spec.rate <= 48_000 {
            spec.rate
        } else if spec.rate % 44_100 == 0 {
            44_100
        } else {
            48_000
        };
        let ch = spec.channels.min(2).max(1);
        let resampler =
            if out_rate != spec.rate { Some(crate::audio::resample::Resampler::new(spec.rate, out_rate, ch as usize)?) } else { None };
        let frames = dec.duration_ms().unwrap_or(t.duration_ms) * out_rate as u64 / 1000;
        let data_len = (frames * ch as u64 * 2).min(u32::MAX as u64 - 64) as u32;
        let mut h = Vec::with_capacity(44);
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&(36 + data_len).to_le_bytes());
        h.extend_from_slice(b"WAVEfmt ");
        h.extend_from_slice(&16u32.to_le_bytes());
        h.extend_from_slice(&1u16.to_le_bytes());
        h.extend_from_slice(&ch.to_le_bytes());
        h.extend_from_slice(&out_rate.to_le_bytes());
        h.extend_from_slice(&(out_rate * ch as u32 * 2).to_le_bytes());
        h.extend_from_slice(&(ch * 2).to_le_bytes());
        h.extend_from_slice(&16u16.to_le_bytes());
        h.extend_from_slice(b"data");
        h.extend_from_slice(&data_len.to_le_bytes());
        Ok(WavStream {
            dec,
            resampler,
            out_spec: StreamSpec { rate: out_rate, channels: ch, bits: 16 },
            header: h,
            buf: Vec::new(),
            pos: 0,
            data_len,
            sent: 0,
            rng: 0xC0FFEE,
        })
    }

    fn total_len(&self) -> usize {
        44 + self.data_len as usize
    }

    /// Start the stream at byte `a` of the WAV file (header included).
    fn start_at(&mut self, a: u64) -> Result<()> {
        if a < 44 {
            self.header.drain(..a as usize);
            return Ok(());
        }
        self.header.clear();
        let frame_bytes = self.out_spec.channels as u64 * 2;
        let data_off = (a - 44).min(self.data_len as u64);
        let frame = data_off / frame_bytes;
        // Seek to a millisecond that falls exactly on a sample (every 10 ms at
        // 44.1 kHz), so every decoder lands on the same frame.
        let rate = self.out_spec.rate.max(1) as u64;
        let step = 1000 / gcd(rate, 1000);
        let ms = frame * 1000 / rate / step * step;
        self.dec.seek_ms(ms)?;
        if let Some(r) = self.resampler.as_mut() {
            r.reset();
        }
        self.sent = data_off as u32;
        self.buf.clear();
        self.pos = 0;
        // The decoder seeks to whole milliseconds: drop the frames between
        // that and the exact frame asked for, plus any part of a frame, so the
        // bytes line up exactly with the full stream.
        let extra_frames = frame - ms * rate / 1000;
        let mut skip = (extra_frames * frame_bytes + data_off % frame_bytes) as usize;
        while skip > 0 {
            if !self.refill().map_err(|e| anyhow!(e))? {
                break;
            }
            let n = skip.min(self.buf.len());
            self.pos = n;
            skip -= n;
        }
        Ok(())
    }

    fn refill(&mut self) -> std::io::Result<bool> {
        let Some(block) = self.dec.next_block().map_err(std::io::Error::other)? else { return Ok(false) };
        let in_ch = self.dec.spec().channels.max(1) as usize;
        let out_ch = self.out_spec.channels as usize;
        let mut v: Vec<i32> = block.chunks_exact(in_ch).flat_map(|f| (0..out_ch).map(move |c| f[c.min(in_ch - 1)])).collect();
        if let Some(r) = self.resampler.as_mut() {
            v = r.process(&v);
        }
        self.buf.clear();
        self.pos = 0;
        for s in v {
            // TPDF dither to 16 bit.
            let mut x = self.rng;
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.rng = x;
            let d = ((x & 0xFFFF) as i64 - ((x >> 16) & 0xFFFF) as i64) as i64;
            let q = ((s as i64 + d) >> 16).clamp(i16::MIN as i64, i16::MAX as i64) as i16;
            self.buf.extend_from_slice(&q.to_le_bytes());
        }
        Ok(true)
    }
}

impl Read for WavStream {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if !self.header.is_empty() {
            let n = self.header.len().min(out.len());
            out[..n].copy_from_slice(&self.header[..n]);
            self.header.drain(..n);
            return Ok(n);
        }
        if self.sent >= self.data_len {
            return Ok(0);
        }
        while self.pos >= self.buf.len() {
            if !self.refill()? {
                // Pad with silence up to the declared length.
                let n = ((self.data_len - self.sent) as usize).min(out.len());
                out[..n].fill(0);
                self.sent += n as u32;
                return Ok(n);
            }
        }
        let n = (self.buf.len() - self.pos).min(out.len()).min((self.data_len - self.sent) as usize);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        self.sent += n as u32;
        Ok(n)
    }
}

// ---------------------------------------------------------------------------
// Control

#[derive(Debug, Clone, Default)]
pub struct RemoteStatus {
    pub state: String,
    pub position_ms: u64,
    pub duration_ms: u64,
    /// The Orpheus track the player is on, from its stream URL. Players move on
    /// to the queued next track by themselves, so this is how we notice.
    pub track_id: Option<crate::model::TrackId>,
    /// Player volume 0..1, when asked for.
    pub volume: Option<f32>,
}

/// Our stream URLs look like `http://ip:port/t/<id>.<ext>`.
pub fn track_id_from_uri(uri: &str) -> Option<crate::model::TrackId> {
    let uri = uri.replace("&amp;", "&");
    let i = uri.find("/t/")?;
    uri[i + 3..].split(['.', '?', '/']).next()?.parse().ok()
}

pub struct RendererSession {
    pub renderer: Renderer,
    local_ip: IpAddr,
}

fn local_ip_towards(ip: IpAddr) -> Result<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0")?;
    s.connect(SocketAddr::new(ip, 1900))?;
    Ok(s.local_addr()?.ip())
}

fn didl(t: &Track, url: &str, mime: &str, art: Option<&str>) -> String {
    let proto = format!("http-get:*:{mime}:*");
    let art = art.map(|a| format!("<upnp:albumArtURI>{}</upnp:albumArtURI>", escape(a))).unwrap_or_default();
    format!(
        "<DIDL-Lite xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\"><item id=\"{}\" parentID=\"0\" restricted=\"1\"><dc:title>{}</dc:title><dc:creator>{}</dc:creator><upnp:artist>{}</upnp:artist><upnp:album>{}</upnp:album>{art}<upnp:class>object.item.audioItem.musicTrack</upnp:class><res protocolInfo=\"{}\" duration=\"{}.000\">{}</res></item></DIDL-Lite>",
        t.id,
        escape(&t.display_title()),
        escape(t.display_artist()),
        escape(t.display_artist()),
        escape(&t.album),
        proto,
        hms(t.duration_ms),
        escape(url)
    )
}

impl RendererSession {
    pub fn new(renderer: Renderer) -> Result<RendererSession> {
        let local_ip = local_ip_towards(renderer.ip)?;
        Ok(RendererSession { renderer, local_ip })
    }

    fn profile(&self) -> Profile {
        Profile { max_bits: self.renderer.max_bits, max_rate: self.renderer.max_rate }
    }

    pub fn play(&self, server: &MediaServer, t: &Track) -> Result<()> {
        let (url, mime) = server.publish(t, self.local_ip, self.profile());
        let _ = soap(&self.renderer.avtransport, AVT, "Stop", &[("InstanceID", "0".into())]);
        soap(
            &self.renderer.avtransport,
            AVT,
            "SetAVTransportURI",
            &[("InstanceID", "0".into()), ("CurrentURI", url.clone()), ("CurrentURIMetaData", didl(t, &url, mime, None))],
        )?;
        soap(&self.renderer.avtransport, AVT, "Play", &[("InstanceID", "0".into()), ("Speed", "1".into())])?;
        Ok(())
    }

    /// Queue the next track for gapless transitions where the renderer supports it.
    pub fn set_next(&self, server: &MediaServer, t: &Track) -> Result<()> {
        let (url, mime) = server.publish(t, self.local_ip, self.profile());
        soap(
            &self.renderer.avtransport,
            AVT,
            "SetNextAVTransportURI",
            &[("InstanceID", "0".into()), ("NextURI", url.clone()), ("NextURIMetaData", didl(t, &url, mime, None))],
        )?;
        Ok(())
    }

    pub fn pause(&self) -> Result<()> {
        soap(&self.renderer.avtransport, AVT, "Pause", &[("InstanceID", "0".into())]).map(|_| ())
    }

    pub fn resume(&self) -> Result<()> {
        soap(&self.renderer.avtransport, AVT, "Play", &[("InstanceID", "0".into()), ("Speed", "1".into())]).map(|_| ())
    }

    pub fn stop(&self) -> Result<()> {
        soap(&self.renderer.avtransport, AVT, "Stop", &[("InstanceID", "0".into())]).map(|_| ())
    }

    pub fn seek(&self, ms: u64) -> Result<()> {
        soap(&self.renderer.avtransport, AVT, "Seek", &[("InstanceID", "0".into()), ("Unit", "REL_TIME".into()), ("Target", hms(ms))])
            .map(|_| ())
    }

    pub fn set_volume(&self, v: f32) -> Result<()> {
        let level = ((v.clamp(0.0, 1.0) * 100.0).round() as u32).to_string();
        if let Some(g) = &self.renderer.group_rendering {
            // Sonos: set the whole room/group, as the Sonos app does.
            if soap(g, GRC, "SetGroupVolume", &[("InstanceID", "0".into()), ("DesiredVolume", level.clone())]).is_ok() {
                return Ok(());
            }
        }
        let rc = self.renderer.rendering.as_ref().ok_or_else(|| anyhow!("renderer has no volume control"))?;
        soap(
            rc,
            RC,
            "SetVolume",
            &[
                ("InstanceID", "0".into()),
                ("Channel", "Master".into()),
                ("DesiredVolume", ((v.clamp(0.0, 1.0) * 100.0).round() as u32).to_string()),
            ],
        )
        .map(|_| ())
    }

    pub fn status(&self, with_volume: bool) -> Result<RemoteStatus> {
        let p = soap(&self.renderer.avtransport, AVT, "GetPositionInfo", &[("InstanceID", "0".into())])?;
        let s = soap(&self.renderer.avtransport, AVT, "GetTransportInfo", &[("InstanceID", "0".into())])?;
        Ok(RemoteStatus {
            state: tag(&s, "CurrentTransportState").unwrap_or("UNKNOWN").to_string(),
            position_ms: tag(&p, "RelTime").map(parse_hms).unwrap_or(0),
            duration_ms: tag(&p, "TrackDuration").map(parse_hms).unwrap_or(0),
            track_id: tag(&p, "TrackURI").and_then(track_id_from_uri),
            volume: if with_volume { self.volume().ok() } else { None },
        })
    }

    /// The room or group volume, 0..1.
    pub fn volume(&self) -> Result<f32> {
        if let Some(g) = &self.renderer.group_rendering {
            if let Ok(x) = soap(g, GRC, "GetGroupVolume", &[("InstanceID", "0".into())]) {
                if let Some(v) = tag(&x, "CurrentVolume").and_then(|v| v.trim().parse::<f32>().ok()) {
                    return Ok(v / 100.0);
                }
            }
        }
        let rc = self.renderer.rendering.as_ref().ok_or_else(|| anyhow!("renderer has no volume control"))?;
        let x = soap(rc, RC, "GetVolume", &[("InstanceID", "0".into()), ("Channel", "Master".into())])?;
        let v = tag(&x, "CurrentVolume").and_then(|v| v.trim().parse::<f32>().ok()).ok_or_else(|| anyhow!("no volume in reply"))?;
        Ok(v / 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_ranges() {
        assert_eq!(parse_range_value("bytes=0-", 1000), Some((0, 999)));
        assert_eq!(parse_range_value("bytes=500-599", 1000), Some((500, 599)));
        assert_eq!(parse_range_value("bytes=900-5000", 1000), Some((900, 999)));
        assert_eq!(parse_range_value("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range_value("bytes=2000-", 1000), None);
        assert_eq!(parse_range_value("items=0-1", 1000), None);
    }

    #[test]
    fn track_ids_from_stream_urls() {
        assert_eq!(track_id_from_uri("http://192.168.1.4:47100/t/1234.flac"), Some(1234));
        assert_eq!(track_id_from_uri("x-file-cifs://nas/music/a.flac"), None);
    }

    #[test]
    fn time_formats() {
        assert_eq!(hms(3_723_000), "1:02:03");
        assert_eq!(parse_hms("0:03:45"), 225_000);
        assert_eq!(parse_hms("0:00:01.500"), 1_500);
    }

    #[test]
    fn sonos_zone_group_parsing_helpers() {
        let el = r#"<ZoneGroupMember UUID="RINCON_1" Location="http://10.0.0.5:1400/xml/device_description.xml" ZoneName="Living &amp; Dining" Invisible="1" />"#;
        assert_eq!(attr(el, "ZoneName").as_deref(), Some("Living & Dining"));
        assert_eq!(attr(el, "Invisible").as_deref(), Some("1"));
        assert_eq!(attr(el, "Missing"), None);
        assert!(private(Ipv4Addr::new(192, 168, 1, 4)));
        assert!(!private(Ipv4Addr::new(8, 8, 8, 8)));
    }

    #[test]
    fn transcode_profile() {
        let t = Track { codec: "flac".into(), bits: Some(24), sample_rate: 44_100, ..Default::default() };
        assert!(!native_ok(&t, Profile { max_bits: 16, max_rate: 48_000 }));
        assert!(native_ok(&t, Profile { max_bits: 24, max_rate: 48_000 }));
        let hi = Track { sample_rate: 96_000, ..t.clone() };
        assert!(!native_ok(&hi, Profile { max_bits: 24, max_rate: 48_000 }));
    }

    #[test]
    fn xml_helpers() {
        let x = "<a><friendlyName>Living Room</friendlyName><service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/MediaRenderer/AVTransport/Control</controlURL></service></a>";
        assert_eq!(tag(x, "friendlyName"), Some("Living Room"));
        assert_eq!(escape("a<b&c"), "a&lt;b&amp;c");
    }
}
