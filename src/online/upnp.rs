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

// --- Discovery -------------------------------------------------------------

/// SSDP: devices answer a multicast M-SEARCH sent to this address.
const SSDP_MULTICAST: &str = "239.255.255.250:1900";
const SSDP_PORT: u16 = 1900;
/// Hops a search may travel: the home network, not beyond.
const SSDP_TTL_HOPS: u32 = 4;
/// Seconds devices may wait before answering (spreads replies out).
const SSDP_MX_SECS: u32 = 1;
const SSDP_POLL_MS: u64 = 100;
const SSDP_REPLY_MAX_BYTES: usize = 2048;
/// UDP is lossy: the search is sent again this far (1/n) into the wait.
const SSDP_RESEND_AFTER_FRACTION: u32 = 3;
/// Device types players answer to.
const SSDP_PLAYER_TARGETS: &[&str] = &["urn:schemas-upnp-org:device:ZonePlayer:1", "urn:schemas-upnp-org:device:MediaRenderer:1"];

/// Sonos players' control port and paths.
pub const SONOS_PORT: u16 = 1400;
const SONOS_DESCRIPTION_PATH: &str = "/xml/device_description.xml";
const SONOS_TOPOLOGY_PATH: &str = "/ZoneGroupTopology/Control";

/// The port scan (for networks where SSDP replies don't arrive): hosts per
/// thread, and how long to wait for each to accept a connection.
const PORT_SCAN_HOSTS_PER_THREAD: usize = 8;
const PORT_SCAN_CONNECT_TIMEOUT_MS: u64 = 350;
/// Hosts 1 to 254 of each /24 network (0 and 255 are not hosts).
const PORT_SCAN_FIRST_HOST: u8 = 1;
const PORT_SCAN_LAST_HOST: u8 = 254;
/// Carrier-grade NAT (100.64.0.0/10) counts as local too: some home networks use it.
const CGNAT_FIRST_OCTET: u8 = 100;
const CGNAT_SECOND_OCTETS: std::ops::Range<u8> = 64..128;

const DESCRIBE_TIMEOUT_SECS: u64 = 3;
const SOAP_TIMEOUT_SECS: u64 = 5;

// --- What players can take as-is ------------------------------------------

/// Sonos S2 (app version 12 and later) plays 24-bit FLAC; S1 only 16-bit.
const SONOS_S2_FIRST_MAJOR_VERSION: u32 = 12;
const SONOS_MAX_RATE_HZ: u32 = 48_000;
const UPNP_MAX_RATE_HZ: u32 = 192_000;
const HI_RES_BITS: u32 = 24;
const CD_BITS: u32 = 16;
/// UPnP volumes run 0 to 100.
const UPNP_VOLUME_MAX: f32 = 100.0;

// --- WAV streams (for what a player can't take as-is) ----------------------

const WAV_HEADER_BYTES: u64 = 44;
/// The RIFF size field counts everything after its own 8-byte chunk header.
const RIFF_CHUNK_HEADER_BYTES: u32 = 8;
const WAV_FMT_CHUNK_BYTES: u32 = 16;
const WAV_FORMAT_PCM: u16 = 1;
const WAV_BITS: u16 = 16;
const WAV_BYTES_PER_SAMPLE: u16 = 2;
/// Keeps the RIFF size field (data plus header) within a u32.
const WAV_MAX_DATA_BYTES: u64 = u32::MAX as u64 - 64;
/// Rates above Sonos's limit go down to whichever of these the source is a
/// multiple of (88.2 kHz to 44.1 kHz, 96 kHz to 48 kHz), the gentlest conversion.
const RATE_FAMILY_44K_HZ: u32 = 44_100;
const RATE_FAMILY_48K_HZ: u32 = 48_000;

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
    /// "Sonos: Living Room" style name shown in the output lists.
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

/// The text of the first `<name>` element. UPnP replies are small and regular, so a full XML parse isn't needed.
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

/// Undo XML escaping (UPnP nests escaped XML inside replies).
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
    ssdp_search_for(wait, SSDP_PLAYER_TARGETS)
}

/// The SSDP search message for one device type.
fn m_search(target: &str) -> String {
    format!("M-SEARCH * HTTP/1.1\r\nHOST: {SSDP_MULTICAST}\r\nMAN: \"ssdp:discover\"\r\nMX: {SSDP_MX_SECS}\r\nST: {target}\r\n\r\n")
}

/// The LOCATION header of an SSDP reply: the device's description URL.
fn ssdp_location(reply: &str) -> Option<String> {
    reply.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        k.trim().eq_ignore_ascii_case("location").then(|| v.trim().to_string())
    })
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
        // Without these the search may leave by the wrong interface or not at all.
        if let Err(e) = s.set_multicast_if_v4(&ip).and_then(|_| s.set_multicast_ttl_v4(SSDP_TTL_HOPS)) {
            log::debug!("SSDP on {ip}: {e}");
            continue;
        }
        let sock: UdpSocket = s.into();
        if sock.set_read_timeout(Some(Duration::from_millis(SSDP_POLL_MS))).is_ok() {
            socks.push(sock);
        }
    }
    if socks.is_empty() {
        if let Ok(s) = UdpSocket::bind("0.0.0.0:0") {
            if s.set_read_timeout(Some(Duration::from_millis(SSDP_POLL_MS))).is_ok() {
                socks.push(s);
            }
        }
    }
    let send = |socks: &[UdpSocket]| {
        for sock in socks {
            for st in targets {
                if let Err(e) = sock.send_to(m_search(st).as_bytes(), SSDP_MULTICAST) {
                    log::debug!("SSDP search: {e}");
                }
            }
        }
    };
    send(&socks);
    let mut locations = Vec::new();
    let t = Instant::now();
    let mut resent = false;
    let mut buf = [0u8; SSDP_REPLY_MAX_BYTES];
    while t.elapsed() < wait {
        if !resent && t.elapsed() > wait / SSDP_RESEND_AFTER_FRACTION {
            send(&socks);
            resent = true;
        }
        for sock in &socks {
            while let Ok((n, _)) = sock.recv_from(&mut buf) {
                if let Some(loc) = ssdp_location(&String::from_utf8_lossy(&buf[..n])) {
                    if !locations.contains(&loc) {
                        locations.push(loc);
                    }
                }
            }
        }
    }
    locations
}

/// Addresses worth scanning: private ranges and carrier-grade NAT.
fn private(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_private() || (o[0] == CGNAT_FIRST_OCTET && CGNAT_SECOND_OCTETS.contains(&o[1]))
}

/// Probe every host on the local /24 networks for Sonos.
fn sonos_port_scan() -> Vec<String> {
    port_scan(SONOS_PORT, SONOS_DESCRIPTION_PATH)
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
        for h in PORT_SCAN_FIRST_HOST..=PORT_SCAN_LAST_HOST {
            let t = Ipv4Addr::new(o[0], o[1], o[2], h);
            if t != ip {
                targets.push(t);
            }
        }
    }
    targets.sort();
    targets.dedup();
    let found = Arc::new(Mutex::new(Vec::new()));
    let chunks: Vec<Vec<Ipv4Addr>> = targets.chunks(PORT_SCAN_HOSTS_PER_THREAD).map(|c| c.to_vec()).collect();
    let mut handles = Vec::new();
    for chunk in chunks {
        let found = found.clone();
        handles.push(std::thread::spawn(move || {
            for ip in chunk {
                let addr = SocketAddr::new(IpAddr::V4(ip), port);
                if TcpStream::connect_timeout(&addr, Duration::from_millis(PORT_SCAN_CONNECT_TIMEOUT_MS)).is_ok() {
                    found.lock().push(format!("http://{ip}:{port}{path}"));
                }
            }
        }));
    }
    for h in handles {
        // A scanning thread can only fail by panicking; its hosts are then just not found.
        if h.join().is_err() {
            log::warn!("a port-scan thread failed");
        }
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
        format!("http://{a}{SONOS_DESCRIPTION_PATH}")
    } else {
        format!("http://{a}:{SONOS_PORT}{SONOS_DESCRIPTION_PATH}")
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
    out.sort_by_key(|a| (!a.is_sonos, a.name.to_lowercase()));
    log::info!("network players: {}", out.iter().map(|r| r.label()).collect::<Vec<_>>().join(", "));
    out
}

fn describe(location: &str) -> Result<Renderer> {
    let base = url::Url::parse(location)?;
    let xml = crate::net::lan().get(location).timeout(Duration::from_secs(DESCRIBE_TIMEOUT_SECS)).call()?.into_string()?;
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
    // S1 players (Connect, Connect:Amp on S1) take only 16-bit. When the
    // version can't be read, assume S1: a converted stream always plays.
    let s2 = tag(&xml, "displayVersion")
        .and_then(|v| v.split('.').next()?.parse::<u32>().ok())
        .is_some_and(|major| major >= SONOS_S2_FIRST_MAJOR_VERSION);
    Ok(Renderer {
        name,
        model,
        udn,
        ip,
        avtransport: avt.ok_or_else(|| anyhow!("no AVTransport service"))?,
        rendering: rc,
        is_sonos,
        group_rendering: grc,
        max_bits: if !is_sonos || s2 { HI_RES_BITS } else { CD_BITS },
        max_rate: if is_sonos { SONOS_MAX_RATE_HZ } else { UPNP_MAX_RATE_HZ },
        location: location.to_string(),
    })
}

/// Sonos rooms and groups from ZoneGroupTopology, controlled via each group's coordinator.
fn sonos_rooms(any: &Renderer) -> Result<Vec<Renderer>> {
    let url = format!("http://{}:{SONOS_PORT}{SONOS_TOPOLOGY_PATH}", any.ip);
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
        format!("http://{}:{SONOS_PORT}", self.ip)
    }
}

/// The Sonos UUID behind a renderer ("uuid:RINCON_…" or "group:RINCON_…").
pub fn sonos_uuid(r: &Renderer) -> String {
    r.udn.trim_start_matches("group:").trim_start_matches("uuid:").split("::").next().unwrap_or("").to_string()
}

/// Every room in the household, with its group and volume.
pub fn sonos_topology(any_ip: IpAddr) -> Result<Vec<SonosRoom>> {
    let url = format!("http://{any_ip}:{SONOS_PORT}{SONOS_TOPOLOGY_PATH}");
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
    rooms.sort_by_key(|a| a.name.to_lowercase());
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

/// Set one Sonos room's own volume (0 to 100).
pub fn sonos_set_room_volume(room: &SonosRoom, v: u8) -> Result<()> {
    let url = format!("{}/MediaRenderer/RenderingControl/Control", room.base());
    soap(&url, RC, "SetVolume", &[("InstanceID", "0".into()), ("Channel", "Master".into()), ("DesiredVolume", v.min(100).to_string())])?;
    Ok(())
}

/// Call a UPnP action and return the reply body.
pub(crate) fn soap(url: &str, service: &str, action: &str, args: &[(&str, String)]) -> Result<String> {
    let mut body = String::new();
    for (k, v) in args {
        body.push_str(&format!("<{k}>{}</{k}>", escape(v)));
    }
    let env = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{service}\">{body}</u:{action}></s:Body></s:Envelope>"
    );
    let r = crate::net::lan()
        .post(url)
        .timeout(Duration::from_secs(SOAP_TIMEOUT_SECS))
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
    /// Start serving on `port`, or any free port if it's taken, on all
    /// interfaces so players on the LAN can connect.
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
        crate::net::respond_not_found(req)?;
        return Ok(());
    };
    let headers = |mime: &str| vec![crate::net::header("Content-Type", mime), crate::net::header("transferMode.dlna.org", "Streaming")];
    if native_ok(&t, profile) {
        // The file as it is: local, on an SMB share or on a media server alike.
        let f = crate::vfs::open(&t.path)?;
        let len = f.len().ok_or_else(|| anyhow!("{}: unknown length", t.path.display()))?;
        crate::net::respond_ranged(req, f, len, headers(mime(&t)), |f, a| {
            use std::io::Seek;
            f.seek(std::io::SeekFrom::Start(a)).map(|_| ())
        })?;
        return Ok(());
    }
    // Converted to 16-bit WAV. Players seek within a WAV by asking for a
    // byte range: decoding starts at the matching time, so the player gets
    // exactly the bytes it expects. (Without this a seek on the speaker could
    // end the track.)
    let stream = WavStream::new(&t)?;
    let len = stream.total_len();
    crate::net::respond_ranged(req, stream, len, headers("audio/wav"), |s, a| s.start_at(a).map_err(std::io::Error::other))?;
    Ok(())
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a.max(1)
    } else {
        gcd(b, a % b)
    }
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
    dither: crate::audio::dither::Tpdf,
}

/// The sample rate a WAV stream is sent at: as recorded up to Sonos's
/// limit, otherwise the nearest rate of the same family.
fn wav_rate(source_hz: u32) -> u32 {
    if source_hz <= SONOS_MAX_RATE_HZ {
        source_hz
    } else if source_hz.is_multiple_of(RATE_FAMILY_44K_HZ) {
        RATE_FAMILY_44K_HZ
    } else {
        RATE_FAMILY_48K_HZ
    }
}

/// A canonical 44-byte header for 16-bit PCM.
fn wav_header(rate_hz: u32, channels: u16, data_len: u32) -> Vec<u8> {
    let block_align = channels * WAV_BYTES_PER_SAMPLE;
    let mut h = Vec::with_capacity(WAV_HEADER_BYTES as usize);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(WAV_HEADER_BYTES as u32 - RIFF_CHUNK_HEADER_BYTES + data_len).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&WAV_FMT_CHUNK_BYTES.to_le_bytes());
    h.extend_from_slice(&WAV_FORMAT_PCM.to_le_bytes());
    h.extend_from_slice(&channels.to_le_bytes());
    h.extend_from_slice(&rate_hz.to_le_bytes());
    h.extend_from_slice(&(rate_hz * u32::from(block_align)).to_le_bytes());
    h.extend_from_slice(&block_align.to_le_bytes());
    h.extend_from_slice(&WAV_BITS.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data_len.to_le_bytes());
    h
}

impl WavStream {
    fn new(t: &Track) -> Result<WavStream> {
        let dec = Decoder::open(&t.path, t.start_ms, t.end_ms).context("open for streaming")?;
        let spec = dec.spec();
        let out_rate = wav_rate(spec.rate);
        // Mono stays mono; anything wider is sent as stereo (players take two channels).
        let ch = spec.channels.clamp(1, 2);
        let resampler =
            if out_rate != spec.rate { Some(crate::audio::resample::Resampler::new(spec.rate, out_rate, ch as usize)?) } else { None };
        let frames = crate::audio::ms_to_frames(dec.duration_ms().unwrap_or(t.duration_ms), out_rate);
        let data_len = (frames * u64::from(ch * WAV_BYTES_PER_SAMPLE)).min(WAV_MAX_DATA_BYTES) as u32;
        Ok(WavStream {
            dec,
            resampler,
            out_spec: StreamSpec { rate: out_rate, channels: ch, bits: u32::from(WAV_BITS) },
            header: wav_header(out_rate, ch, data_len),
            buf: Vec::new(),
            pos: 0,
            data_len,
            sent: 0,
            dither: crate::audio::dither::Tpdf::default(),
        })
    }

    fn total_len(&self) -> u64 {
        WAV_HEADER_BYTES + u64::from(self.data_len)
    }

    /// Start the stream at byte `a` of the WAV file (header included).
    fn start_at(&mut self, a: u64) -> Result<()> {
        if a < WAV_HEADER_BYTES {
            self.header.drain(..a as usize);
            return Ok(());
        }
        self.header.clear();
        let frame_bytes = u64::from(self.out_spec.channels * WAV_BYTES_PER_SAMPLE);
        let data_off = (a - WAV_HEADER_BYTES).min(u64::from(self.data_len));
        let frame = data_off / frame_bytes;
        // Seek to a millisecond that falls exactly on a sample (every 10 ms at
        // 44.1 kHz), so every decoder lands on the same frame.
        let rate = u64::from(self.out_spec.rate.max(1));
        let step = crate::util::MS_PER_SEC / gcd(rate, crate::util::MS_PER_SEC);
        let ms = crate::audio::frames_to_ms(frame, self.out_spec.rate) / step * step;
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
        let extra_frames = frame - crate::audio::ms_to_frames(ms, self.out_spec.rate);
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
            let q = self.dither.quantise_i16(s);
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

/// A UPnP player's transport state (AVTransport `CurrentTransportState`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TransportState {
    Playing,
    /// Buffering or changing track; treated as playing.
    Transitioning,
    Paused,
    Stopped,
    /// Anything else (NO_MEDIA_PRESENT, vendor states) or no answer yet.
    #[default]
    Unknown,
}

impl TransportState {
    /// Parse the state names from the UPnP AVTransport specification.
    pub fn parse(s: &str) -> TransportState {
        match s {
            "PLAYING" => TransportState::Playing,
            "TRANSITIONING" => TransportState::Transitioning,
            "PAUSED_PLAYBACK" => TransportState::Paused,
            "STOPPED" => TransportState::Stopped,
            _ => TransportState::Unknown,
        }
    }

    /// Playing, or about to be: the play button should show "pause".
    pub fn is_playing(self) -> bool {
        matches!(self, TransportState::Playing | TransportState::Transitioning)
    }

    /// Has a track loaded, playing or paused.
    pub fn is_active(self) -> bool {
        self.is_playing() || self == TransportState::Paused
    }
}

#[derive(Debug, Clone, Default)]
pub struct RemoteStatus {
    pub state: TransportState,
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
    // Connecting a UDP socket sends nothing; it just picks the route (and so
    // our address) towards the player.
    s.connect(SocketAddr::new(ip, SSDP_PORT))?;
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
        crate::util::format_hms_ms(t.duration_ms),
        escape(url)
    )
}

impl RendererSession {
    /// Start controlling a player, learning our LAN address on the way.
    pub fn new(renderer: Renderer) -> Result<RendererSession> {
        let local_ip = local_ip_towards(renderer.ip)?;
        Ok(RendererSession { renderer, local_ip })
    }

    fn profile(&self) -> Profile {
        Profile { max_bits: self.renderer.max_bits, max_rate: self.renderer.max_rate }
    }

    /// Publish the track on the streaming server and tell the player to play it.
    pub fn play(&self, server: &MediaServer, t: &Track) -> Result<()> {
        let (url, mime) = server.publish(t, self.local_ip, self.profile());
        // Some players refuse a new URI while playing. Stopping first is a
        // courtesy; one that's already stopped may answer with an error.
        if let Err(e) = soap(&self.renderer.avtransport, AVT, "Stop", &[("InstanceID", "0".into())]) {
            log::debug!("{}: stop before play: {e:#}", self.renderer.name);
        }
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

    /// Seek within the current track.
    pub fn seek(&self, ms: u64) -> Result<()> {
        soap(
            &self.renderer.avtransport,
            AVT,
            "Seek",
            &[("InstanceID", "0".into()), ("Unit", "REL_TIME".into()), ("Target", crate::util::format_hms_ms(ms))],
        )
        .map(|_| ())
    }

    /// Set the volume (0..1); for a Sonos group, the whole group's volume.
    pub fn set_volume(&self, v: f32) -> Result<()> {
        let level = upnp_volume(v);
        if let Some(g) = &self.renderer.group_rendering {
            // Sonos: set the whole room/group, as the Sonos app does; a player
            // without group volume falls back to its own.
            match soap(g, GRC, "SetGroupVolume", &[("InstanceID", "0".into()), ("DesiredVolume", level.clone())]) {
                Ok(_) => return Ok(()),
                Err(e) => log::debug!("group volume: {e:#}; setting the room's own"),
            }
        }
        let rc = self.renderer.rendering.as_ref().ok_or_else(|| anyhow!("renderer has no volume control"))?;
        soap(rc, RC, "SetVolume", &[("InstanceID", "0".into()), ("Channel", "Master".into()), ("DesiredVolume", level)]).map(|_| ())
    }

    /// Ask where the player is (and its volume, if asked: that's an extra request).
    pub fn status(&self, with_volume: bool) -> Result<RemoteStatus> {
        let p = soap(&self.renderer.avtransport, AVT, "GetPositionInfo", &[("InstanceID", "0".into())])?;
        let s = soap(&self.renderer.avtransport, AVT, "GetTransportInfo", &[("InstanceID", "0".into())])?;
        Ok(RemoteStatus {
            state: tag(&s, "CurrentTransportState").map(TransportState::parse).unwrap_or_default(),
            // Unknown times read as 0: the UI shows 0:00 rather than guessing.
            position_ms: tag(&p, "RelTime").and_then(crate::util::parse_hms_ms).unwrap_or(0),
            duration_ms: tag(&p, "TrackDuration").and_then(crate::util::parse_hms_ms).unwrap_or(0),
            track_id: tag(&p, "TrackURI").and_then(track_id_from_uri),
            volume: if with_volume { self.volume().ok() } else { None },
        })
    }

    /// The room or group volume, 0..1.
    pub fn volume(&self) -> Result<f32> {
        if let Some(g) = &self.renderer.group_rendering {
            match soap(g, GRC, "GetGroupVolume", &[("InstanceID", "0".into())]) {
                Ok(x) => {
                    if let Some(v) = tag(&x, "CurrentVolume").and_then(|v| v.trim().parse::<f32>().ok()) {
                        return Ok(v / UPNP_VOLUME_MAX);
                    }
                }
                Err(e) => log::debug!("group volume: {e:#}; reading the room's own"),
            }
        }
        let rc = self.renderer.rendering.as_ref().ok_or_else(|| anyhow!("renderer has no volume control"))?;
        let x = soap(rc, RC, "GetVolume", &[("InstanceID", "0".into()), ("Channel", "Master".into())])?;
        let v = tag(&x, "CurrentVolume").and_then(|v| v.trim().parse::<f32>().ok()).ok_or_else(|| anyhow!("no volume in reply"))?;
        Ok(v / UPNP_VOLUME_MAX)
    }
}

/// A 0..1 volume as UPnP's whole-number 0..100.
fn upnp_volume(v: f32) -> String {
    ((v.clamp(0.0, 1.0) * UPNP_VOLUME_MAX).round() as u32).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_states_parse() {
        assert_eq!(TransportState::parse("PLAYING"), TransportState::Playing);
        assert_eq!(TransportState::parse("PAUSED_PLAYBACK"), TransportState::Paused);
        assert_eq!(TransportState::parse("NO_MEDIA_PRESENT"), TransportState::Unknown);
        assert!(TransportState::Transitioning.is_playing());
        assert!(TransportState::Paused.is_active() && !TransportState::Paused.is_playing());
        assert!(!TransportState::Stopped.is_active());
    }

    #[test]
    fn track_ids_from_stream_urls() {
        assert_eq!(track_id_from_uri("http://192.168.1.4:47100/t/1234.flac"), Some(1234));
        assert_eq!(track_id_from_uri("x-file-cifs://nas/music/a.flac"), None);
    }

    #[test]
    fn time_formats() {
        assert_eq!(crate::util::format_hms_ms(3_723_000), "1:02:03");
        assert_eq!(upnp_volume(0.355), "36");
        assert_eq!(wav_rate(96_000), 48_000);
        assert_eq!(wav_rate(88_200), 44_100);
        assert_eq!(wav_rate(44_100), 44_100);
        let h = wav_header(44_100, 2, 1000);
        assert_eq!(h.len() as u64, WAV_HEADER_BYTES);
        assert_eq!(u32::from_le_bytes([h[4], h[5], h[6], h[7]]), 1036, "RIFF size = 36 + data");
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
