// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Jellyfin servers as library sources, through Jellyfin's own API.
//!
//! Since Jellyfin 10.9, DLNA is an optional plugin rather than part of the
//! server, so most Jellyfin servers can't be read the way [`super::dlna`]
//! reads Plex. Orpheus talks to them directly instead:
//!
//! - **Finding** a server: a UDP broadcast of "Who is JellyfinServer?" to
//!   port 7359, which servers on the same network answer, or an address the
//!   user types (checked with `GET /System/Info/Public`).
//! - **Signing in**: `POST /Users/AuthenticateByName` returns an access token.
//!   Only the token is kept, in the desktop keyring (see [`crate::credentials`]),
//!   under the server's library root. The password itself is never stored.
//! - **Reading** the music: `GET /Items` for every audio item, a page at a time.
//! - **Playing**: tracks are stored as `jellyfin://<server id>/<item id>.<ext>`.
//!   [`crate::vfs`] turns that into the stream of the original file
//!   (`/Audio/<id>/stream?static=true`) and sends the token in the
//!   `Authorization` header, so it never appears in the library, in a URL, or
//!   in anything handed to a network player (Sonos fetches from Orpheus).
//!
//! API reference: <https://api.jellyfin.org>

use crate::library::Library;
use crate::model::Track;
use anyhow::{anyhow, Context, Result};
use parking_lot::RwLock;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::net::UdpSocket;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Library roots of Jellyfin servers start with this, followed by the server id.
pub const ROOT_SCHEME: &str = "jellyfin://";
/// The badge shown beside Jellyfin albums until the user renames it.
pub const BADGE: &str = "Jellyfin";

/// Jellyfin answers discovery broadcasts on this UDP port.
const DISCOVERY_PORT: u16 = 7359;
const DISCOVERY_MESSAGE: &[u8] = b"Who is JellyfinServer?";
const DISCOVERY_REPLY_MAX_BYTES: usize = 4096;
const DISCOVERY_POLL_MS: u64 = 100;
/// Looking for a server that moved: long enough for slow replies.
const LOCATE_WAIT_MS: u64 = 2500;
/// Jellyfin's default HTTP port, assumed when an address has none.
const DEFAULT_PORT: u16 = 8096;
/// How Orpheus names itself in the server's dashboard (Dashboard > Devices).
const CLIENT_NAME: &str = "Orpheus";
/// Songs asked for per request while reading a library.
const PAGE_SIZE: u32 = 500;
/// Jellyfin gives durations in ticks of 100 ns.
const TICKS_PER_MS: u64 = 10_000;
const BITS_PER_KILOBIT: u32 = 1_000;
/// Covers are fetched no taller than this.
const COVER_MAX_HEIGHT_PX: u32 = 1000;
const HTTP_UNAUTHORIZED: u16 = 401;
const HTTP_FORBIDDEN: u16 = 403;

/// A Jellyfin server, as found on the network or at a typed address.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerInfo {
    /// The server's permanent id (it survives address changes).
    pub id: String,
    /// The name its owner gave it.
    pub name: String,
    /// Base URL, e.g. `http://192.168.1.20:8096` (with any base path).
    pub address: String,
    /// Server version, when known (discovery replies don't say).
    pub version: String,
}

impl ServerInfo {
    /// This server's library root.
    pub fn root(&self) -> String {
        root_for(&self.id)
    }

    /// The host part of its address, for "Jellyfin at 192.168.1.20".
    pub fn host(&self) -> String {
        url::Url::parse(&self.address).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default()
    }
}

/// Library root for a server.
pub fn root_for(server_id: &str) -> String {
    format!("{ROOT_SCHEME}{server_id}")
}

/// The server id in a library root made by [`root_for`].
pub fn id_of(root: &str) -> &str {
    root.trim_start_matches(ROOT_SCHEME)
}

/// The access token didn't work (expired, revoked in the dashboard, or the
/// user's password changed): the user needs to sign in again.
#[derive(Debug)]
pub struct SignedOut;

impl std::fmt::Display for SignedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "signed out of the Jellyfin server")
    }
}

impl std::error::Error for SignedOut {}

/// Is this error a [`SignedOut`]?
pub fn is_signed_out(e: &anyhow::Error) -> bool {
    e.downcast_ref::<SignedOut>().is_some()
}

// ----------------------------------------------------------------------------
// Who we are, for the server's dashboard

/// FNV-1a, 64-bit: a tiny hash whose result never changes between builds
/// (unlike the standard library's), so the device id stays the same.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    bytes.iter().fold(OFFSET, |h, &b| (h ^ u64::from(b)).wrapping_mul(PRIME))
}

/// A stable id for this computer, so Jellyfin lists Orpheus once in its
/// Devices page however often it signs in. Derived from the machine id
/// (hashed, so the id itself isn't disclosed).
fn device_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        let machine = std::fs::read_to_string("/etc/machine-id").unwrap_or_else(|_| device_name());
        format!("{:016x}", fnv1a_64(format!("orpheus:{}", machine.trim()).as_bytes()))
    })
}

fn device_name() -> String {
    std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_string()).ok().filter(|h| !h.is_empty()).unwrap_or_else(|| "Linux".into())
}

/// A value in the Authorization header: percent-encoded, as Jellyfin expects.
fn header_value(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20")
}

/// The `Authorization` header Jellyfin wants on every request: who the
/// client is and, once signed in, the access token.
pub fn authorization(token: Option<&str>) -> String {
    let mut h = format!(
        "MediaBrowser Client=\"{}\", Device=\"{}\", DeviceId=\"{}\", Version=\"{}\"",
        header_value(CLIENT_NAME),
        header_value(&device_name()),
        device_id(),
        env!("CARGO_PKG_VERSION")
    );
    if let Some(t) = token {
        h.push_str(&format!(", Token=\"{}\"", header_value(t)));
    }
    h
}

// ----------------------------------------------------------------------------
// Finding servers

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DiscoveryReply {
    address: String,
    id: String,
    #[serde(default)]
    name: String,
}

/// A server from its reply to the discovery broadcast (JSON).
fn parse_discovery_reply(bytes: &[u8]) -> Option<ServerInfo> {
    let r: DiscoveryReply = serde_json::from_slice(bytes).ok()?;
    let address = normalise_address(&r.address)?;
    (!r.id.is_empty()).then(|| ServerInfo { id: r.id, name: r.name, address, version: String::new() })
}

/// Jellyfin servers on the local network that answer within `wait`.
/// (Broadcasts don't cross routers, so servers elsewhere are added by address.)
pub fn discover(wait: Duration) -> Vec<ServerInfo> {
    let sock = match UdpSocket::bind(("0.0.0.0", 0)) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("Jellyfin discovery: {e}");
            return Vec::new();
        }
    };
    let sent = sock.set_broadcast(true).and_then(|()| sock.send_to(DISCOVERY_MESSAGE, ("255.255.255.255", DISCOVERY_PORT)));
    if let Err(e) = sent {
        log::warn!("Jellyfin discovery broadcast: {e}");
        return Vec::new();
    }
    if let Err(e) = sock.set_read_timeout(Some(Duration::from_millis(DISCOVERY_POLL_MS))) {
        log::warn!("Jellyfin discovery: {e}");
        return Vec::new();
    }
    let deadline = Instant::now() + wait;
    let mut found: Vec<ServerInfo> = Vec::new();
    let mut buf = [0u8; DISCOVERY_REPLY_MAX_BYTES];
    while Instant::now() < deadline {
        // A timeout just means nobody else has answered yet.
        if let Ok((n, from)) = sock.recv_from(&mut buf) {
            match parse_discovery_reply(&buf[..n]) {
                Some(s) if !found.iter().any(|f| f.id == s.id) => found.push(s),
                Some(_) => {}
                None => log::debug!("Jellyfin discovery: unreadable reply from {from}"),
            }
        }
    }
    found.sort_by_key(|s| s.name.to_lowercase());
    found
}

/// A server's base URL from what people type: `192.168.1.20` (port 8096 is
/// assumed), `jellyfin.local:8920`, or a full URL with any base path.
pub fn normalise_address(input: &str) -> Option<String> {
    let s = input.trim().trim_end_matches('/');
    if s.is_empty() {
        return None;
    }
    let with_scheme = if s.contains("://") { s.to_string() } else { format!("http://{s}") };
    let mut u = url::Url::parse(&with_scheme).ok()?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
        return None;
    }
    // A bare host means Jellyfin's usual port; a URL with a scheme keeps its own.
    if !s.contains("://") && u.port().is_none() {
        u.set_port(Some(DEFAULT_PORT)).ok()?;
    }
    Some(u.as_str().trim_end_matches('/').to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PublicInfo {
    #[serde(default)]
    id: String,
    #[serde(default)]
    server_name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    product_name: String,
}

/// Is there a Jellyfin server at this address? Doesn't need a sign-in.
pub fn probe(input: &str) -> Result<ServerInfo> {
    let address = normalise_address(input).ok_or_else(|| anyhow!("{input:?} isn't a server address"))?;
    let info: PublicInfo = crate::net::lan().get(&format!("{address}/System/Info/Public")).call()?.into_json()?;
    // Other servers (Emby, Navidrome) answer this too; all speak enough of the same API.
    if info.id.is_empty() {
        return Err(anyhow!("{address} isn't a Jellyfin server"));
    }
    log::info!("{address}: {} {} ({})", info.product_name, info.version, info.server_name);
    Ok(ServerInfo { id: info.id, name: info.server_name, address, version: info.version })
}

/// Find a server by id: at its last known address first, then on the network.
pub fn locate(id: &str, last_address: &str) -> Option<ServerInfo> {
    if !last_address.is_empty() {
        match probe(last_address) {
            Ok(s) if s.id == id => return Some(s),
            Ok(s) => log::info!("{last_address} is now a different Jellyfin server ({})", s.name),
            Err(e) => log::debug!("{last_address}: {e:#}"),
        }
    }
    let found = discover(Duration::from_millis(LOCATE_WAIT_MS));
    let s = found.into_iter().find(|s| s.id == id)?;
    // Discovery replies don't include the version; ask, but it's only for show.
    Some(probe(&s.address).unwrap_or(s))
}

// ----------------------------------------------------------------------------
// Signing in

/// A signed-in connection to one server.
#[derive(Debug, Clone)]
struct Session {
    address: String,
    token: String,
}

fn sessions() -> &'static RwLock<HashMap<String, Session>> {
    static S: OnceLock<RwLock<HashMap<String, Session>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Make a server's sign-in known (at start-up, from the keyring, or after
/// signing in), or update its address after it moved.
pub fn set_session(server_id: &str, address: &str, token: &str) {
    sessions().write().insert(server_id.to_string(), Session { address: address.to_string(), token: token.to_string() });
}

/// Forget a server's sign-in for this session (it's being removed).
pub fn forget_session(server_id: &str) {
    sessions().write().remove(server_id);
}

fn session(server_id: &str) -> Result<Session> {
    sessions().read().get(server_id).cloned().ok_or_else(|| anyhow::Error::new(SignedOut))
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct AuthReply {
    access_token: String,
}

/// Sign in with a user name and password. Returns the access token to keep.
pub fn sign_in(address: &str, user: &str, password: &str) -> Result<String> {
    let reply = crate::net::lan()
        .post(&format!("{address}/Users/AuthenticateByName"))
        .set("Authorization", &authorization(None))
        .send_json(serde_json::json!({ "Username": user, "Pw": password }));
    match reply {
        Ok(r) => Ok(r.into_json::<AuthReply>()?.access_token),
        Err(ureq::Error::Status(HTTP_UNAUTHORIZED | HTTP_FORBIDDEN, _)) => Err(anyhow!("the user name or password wasn't accepted")),
        Err(e) => Err(e).context("signing in"),
    }
}

/// End the server-side session (so it disappears from the dashboard). Best
/// effort: the server may be off, and the token is forgotten here anyway.
pub fn sign_out(address: &str, token: &str) {
    let r = crate::net::lan().post(&format!("{address}/Sessions/Logout")).set("Authorization", &authorization(Some(token))).call();
    if let Err(e) = r {
        log::debug!("Jellyfin sign-out at {address}: {e}");
    }
}

/// GET an API path as the signed-in user. A 401 becomes [`SignedOut`].
fn get_json<T: DeserializeOwned>(s: &Session, path_and_query: &str) -> Result<T> {
    let r = crate::net::lan().get(&format!("{}{path_and_query}", s.address)).set("Authorization", &authorization(Some(&s.token))).call();
    match r {
        Ok(resp) => Ok(resp.into_json()?),
        Err(ureq::Error::Status(HTTP_UNAUTHORIZED, _)) => Err(anyhow::Error::new(SignedOut)),
        Err(e) => Err(e.into()),
    }
}

// ----------------------------------------------------------------------------
// Reading the music

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct MediaStream {
    #[serde(rename = "Type")]
    kind: String,
    codec: Option<String>,
    sample_rate: Option<u32>,
    bit_depth: Option<u32>,
    channels: Option<u16>,
    bit_rate: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct MediaSource {
    container: Option<String>,
    size: Option<u64>,
    bitrate: Option<u32>,
    media_streams: Option<Vec<MediaStream>>,
}

/// One song, as `GET /Items` describes it (only the fields Orpheus uses).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Item {
    id: String,
    name: String,
    album: Option<String>,
    album_artist: Option<String>,
    artists: Option<Vec<String>>,
    genres: Option<Vec<String>>,
    index_number: Option<u32>,
    parent_index_number: Option<u32>,
    production_year: Option<i32>,
    run_time_ticks: Option<u64>,
    container: Option<String>,
    album_id: Option<String>,
    album_primary_image_tag: Option<String>,
    image_tags: Option<HashMap<String, String>>,
    media_sources: Option<Vec<MediaSource>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ItemsPage {
    #[serde(default)]
    items: Vec<Item>,
    #[serde(default)]
    total_record_count: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Me {
    id: String,
}

/// The file extension for a container Jellyfin names ("flac", "mp3", or a
/// list such as "mov,mp4,m4a,3gp" for MP4 audio).
fn extension_for(container: &str) -> String {
    let first = container.split(',').next().unwrap_or("").trim().to_ascii_lowercase();
    match first.as_str() {
        "mov" | "mp4" | "m4a" | "m4b" => "m4a".into(),
        "" => "bin".into(),
        other => other.into(),
    }
}

/// Orpheus's codec name for Jellyfin's (FFmpeg's) codec name.
fn codec_name(jellyfin_codec: &str, ext: &str) -> String {
    let c = jellyfin_codec.to_ascii_lowercase();
    let name = match c.as_str() {
        "flac" | "mp3" | "aac" | "alac" | "vorbis" | "opus" | "wavpack" | "ape" => c.as_str(),
        "wmav1" | "wmav2" | "wmapro" | "wmalossless" => "wma",
        "musepack7" | "musepack8" | "mpc" => "musepack",
        _ if c.starts_with("pcm_") && (ext == "aif" || ext == "aiff") => "aiff",
        _ if c.starts_with("pcm_") => "wav",
        _ => "audio",
    };
    name.to_string()
}

impl Item {
    fn source(&self) -> Option<&MediaSource> {
        self.media_sources.as_ref()?.first()
    }

    fn audio_stream(&self) -> Option<&MediaStream> {
        self.source()?.media_streams.as_ref()?.iter().find(|s| s.kind.eq_ignore_ascii_case("audio"))
    }

    /// The library track for this song on server `server_id`.
    pub fn to_track(&self, server_id: &str) -> Track {
        let container = self.source().and_then(|s| s.container.clone()).or_else(|| self.container.clone()).unwrap_or_default();
        let ext = extension_for(&container);
        let stream = self.audio_stream();
        let codec = codec_name(stream.and_then(|s| s.codec.as_deref()).unwrap_or(&ext), &ext);
        let lossy = matches!(codec.as_str(), "mp3" | "aac" | "vorbis" | "opus" | "wma" | "musepack");
        let bits_per_sec = stream.and_then(|s| s.bit_rate).or_else(|| self.source().and_then(|s| s.bitrate));
        let artists = self.artists.clone().unwrap_or_default();
        Track {
            path: format!("{ROOT_SCHEME}{server_id}/{}.{ext}", self.id).into(),
            title: self.name.clone(),
            artist: if artists.is_empty() { self.album_artist.clone().unwrap_or_default() } else { artists.join(", ") },
            album: self.album.clone().unwrap_or_default(),
            album_artist: self.album_artist.clone().unwrap_or_default(),
            genre: self.genres.as_ref().and_then(|g| g.first().cloned()).unwrap_or_default(),
            year: self.production_year,
            track_no: self.index_number,
            disc_no: self.parent_index_number,
            duration_ms: self.run_time_ticks.unwrap_or(0) / TICKS_PER_MS,
            sample_rate: stream.and_then(|s| s.sample_rate).unwrap_or(0),
            bits: stream.and_then(|s| s.bit_depth).filter(|_| !lossy),
            channels: stream.and_then(|s| s.channels).unwrap_or(2),
            bitrate_kbps: bits_per_sec.map(|b| b / BITS_PER_KILOBIT),
            codec,
            // As with DLNA: the size stands in for a modification time, so a
            // re-encoded file is noticed.
            mtime: self.source().and_then(|s| s.size).unwrap_or(0) as i64,
            root: root_for(server_id),
            ..Default::default()
        }
    }

    /// The album's cover (or the song's own picture), if the server has one.
    /// Jellyfin serves images without a sign-in.
    fn cover_url(&self, address: &str) -> Option<String> {
        let (owner, tag) = match (&self.album_id, &self.album_primary_image_tag) {
            (Some(album), Some(tag)) => (album.clone(), tag.clone()),
            _ => (self.id.clone(), self.image_tags.as_ref()?.get("Primary")?.clone()),
        };
        Some(format!("{address}/Items/{owner}/Images/Primary?tag={tag}&maxHeight={COVER_MAX_HEIGHT_PX}"))
    }
}

/// Every song the signed-in user can see on the server.
fn catalogue(s: &Session, progress: &mut dyn FnMut(usize)) -> Result<Vec<Item>> {
    let me: Me = get_json(s, "/Users/Me")?;
    let mut out: Vec<Item> = Vec::new();
    loop {
        let page: ItemsPage = get_json(
            s,
            &format!(
                "/Items?userId={}&IncludeItemTypes=Audio&Recursive=true&Fields=MediaSources,Genres&SortBy=SortName\
                 &EnableTotalRecordCount=true&StartIndex={}&Limit={PAGE_SIZE}",
                me.id,
                out.len()
            ),
        )?;
        let got = page.items.len();
        out.extend(page.items);
        progress(out.len());
        if got == 0 || out.len() >= page.total_record_count {
            return Ok(out);
        }
    }
}

/// Bring the library up to date with one signed-in server. Returns the
/// number of songs.
pub fn sync(lib: &mut Library, server_id: &str, progress: &mut dyn FnMut(usize)) -> Result<usize> {
    let s = session(server_id)?;
    let items = catalogue(&s, progress)?;
    let tracks: Vec<Track> = items.iter().map(|i| i.to_track(server_id)).collect();
    lib.replace_source_tracks(&root_for(server_id), &tracks)?;

    // Album covers, once per album.
    let mut done: HashSet<(String, String)> = HashSet::new();
    for (it, t) in items.iter().zip(&tracks) {
        let Some(url) = it.cover_url(&s.address) else { continue };
        if done.insert((t.group_artist().to_lowercase(), t.album.to_lowercase())) {
            if let Err(e) = super::artwork::cache_remote(t.group_artist(), &t.album, &url) {
                log::info!("Jellyfin cover for {}: {e:#}", t.album);
            }
        }
    }
    Ok(tracks.len())
}

// ----------------------------------------------------------------------------
// Playing

/// The server id and item id in a track path made by [`Item::to_track`].
pub fn parse_path(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix(ROOT_SCHEME)?;
    let (server, file) = rest.split_once('/')?;
    let item = file.split('.').next()?;
    (!server.is_empty() && !item.is_empty()).then_some((server, item))
}

/// How to fetch a `jellyfin://` track: the stream URL of the original file,
/// and the `Authorization` header value to send with it.
pub fn stream_request(path: &str) -> std::io::Result<(String, String)> {
    let (server, item) =
        parse_path(path).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("not a Jellyfin track: {path}")))?;
    let s =
        session(server).map_err(|_| std::io::Error::new(std::io::ErrorKind::PermissionDenied, "not signed in to this Jellyfin server"))?;
    Ok((format!("{}/Audio/{item}/stream?static=true", s.address), authorization(Some(&s.token))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_people_type() {
        assert_eq!(normalise_address("192.168.1.20").as_deref(), Some("http://192.168.1.20:8096"));
        assert_eq!(normalise_address("jellyfin.local:8920/").as_deref(), Some("http://jellyfin.local:8920"));
        assert_eq!(normalise_address("https://media.example.org").as_deref(), Some("https://media.example.org"));
        assert_eq!(normalise_address("http://nas/jellyfin/").as_deref(), Some("http://nas/jellyfin"));
        assert_eq!(normalise_address(""), None);
        assert_eq!(normalise_address("ftp://nas"), None);
    }

    #[test]
    fn discovery_replies_parse() {
        let reply =
            br#"{"Address":"http://192.168.1.20:8096","Id":"17be1319e5ed41c0b95361ed7b979f55","Name":"Den","EndpointAddress":null}"#;
        let s = parse_discovery_reply(reply).expect("a server");
        assert_eq!(
            (s.id.as_str(), s.name.as_str(), s.address.as_str()),
            ("17be1319e5ed41c0b95361ed7b979f55", "Den", "http://192.168.1.20:8096")
        );
        assert_eq!(s.host(), "192.168.1.20");
        assert_eq!(parse_discovery_reply(b"hello"), None);
    }

    #[test]
    fn items_become_tracks() {
        let json = r#"{"Id":"a1b2","Name":"So What","Album":"Kind of Blue","AlbumArtist":"Miles Davis","Artists":["Miles Davis","John Coltrane"],
            "Genres":["Jazz"],"IndexNumber":1,"ParentIndexNumber":1,"ProductionYear":1959,"RunTimeTicks":5640000000,
            "AlbumId":"alb9","AlbumPrimaryImageTag":"t0",
            "MediaSources":[{"Container":"flac","Size":61000000,"Bitrate":1411000,
              "MediaStreams":[{"Type":"Audio","Codec":"flac","SampleRate":96000,"BitDepth":24,"Channels":2}]}]}"#;
        let item: Item = serde_json::from_str(json).expect("item");
        let t = item.to_track("srv1");
        assert_eq!(t.path.to_string_lossy(), "jellyfin://srv1/a1b2.flac");
        assert_eq!(t.root, "jellyfin://srv1");
        assert_eq!(
            (t.title.as_str(), t.artist.as_str(), t.album_artist.as_str()),
            ("So What", "Miles Davis, John Coltrane", "Miles Davis")
        );
        assert_eq!((t.duration_ms, t.sample_rate, t.bits, t.codec.as_str()), (564_000, 96_000, Some(24), "flac"));
        assert_eq!((t.year, t.track_no, t.genre.as_str(), t.bitrate_kbps), (Some(1959), Some(1), "Jazz", Some(1411)));
        assert_eq!(item.cover_url("http://h:8096").as_deref(), Some("http://h:8096/Items/alb9/Images/Primary?tag=t0&maxHeight=1000"));
        assert_eq!(parse_path("jellyfin://srv1/a1b2.flac"), Some(("srv1", "a1b2")));
        assert_eq!(parse_path("jellyfin://srv1/"), None);
    }

    #[test]
    fn lossy_and_mp4_items() {
        let json = r#"{"Id":"x","Name":"Track","MediaSources":[{"Container":"mov,mp4,m4a,3gp","MediaStreams":[{"Type":"Audio","Codec":"aac","BitRate":256000,"BitDepth":16}]}]}"#;
        let t = serde_json::from_str::<Item>(json).expect("item").to_track("s");
        assert_eq!((t.codec.as_str(), t.bits, t.bitrate_kbps), ("aac", None, Some(256)));
        assert!(t.path.to_string_lossy().ends_with("x.m4a"));
        // Missing fields and nulls are fine.
        let bare = serde_json::from_str::<Item>(r#"{"Id":"y","Name":"Bare","Artists":null,"MediaSources":null}"#).expect("item");
        assert_eq!(bare.to_track("s").codec, "audio");
    }

    #[test]
    fn device_identity_is_stable_and_encoded() {
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(device_id(), device_id());
        let h = authorization(Some("abc"));
        assert!(h.starts_with("MediaBrowser Client=\"Orpheus\""));
        assert!(h.ends_with(", Token=\"abc\""));
        assert_eq!(header_value("Living Room PC"), "Living%20Room%20PC");
    }

    /// Needs a Jellyfin server (or the development stand-in):
    /// ORPHEUS_JELLYFIN_TEST="address user password" cargo test jellyfin -- --ignored
    #[test]
    #[ignore]
    fn live_server_signs_in_reads_and_plays() {
        let Ok(spec) = std::env::var("ORPHEUS_JELLYFIN_TEST") else { return };
        let mut it = spec.split_whitespace();
        let (addr, user, pass) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
        let server = probe(addr).expect("a Jellyfin server");
        eprintln!("found {server:?}");
        let found = discover(Duration::from_millis(800));
        eprintln!("discovered: {found:?}");
        assert!(found.iter().any(|f| f.id == server.id), "answers the discovery broadcast");
        assert_eq!(locate(&server.id, "").map(|s| s.id), Some(server.id.clone()), "found again by id");

        let wrong = sign_in(&server.address, user, "not-the-password").unwrap_err();
        assert!(format!("{wrong:#}").contains("wasn't accepted"), "{wrong:#}");
        // Not signed in yet: streaming is refused, cleanly.
        let path = format!("{ROOT_SCHEME}{}/item0.flac", server.id);
        assert!(stream_request(&path).is_err());

        let token = sign_in(&server.address, user, pass).expect("signed in");
        set_session(&server.id, &server.address, &token);
        let dir = std::env::temp_dir().join(format!("orpheus-jf-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut lib = Library::open(&dir.join("lib.db")).expect("library");
        let mut seen = 0;
        let n = sync(&mut lib, &server.id, &mut |c| seen = c).expect("synced");
        assert_eq!((n, seen), (7, 7), "every song, across pages");
        assert_eq!(lib.count_in_root(&server.root()), 7);

        // Play the first track through the file layer, with seeking.
        let mut d = crate::audio::decoder::Decoder::open(std::path::Path::new(&path), 0, None).expect("open stream");
        assert_eq!(d.spec().rate, 96_000);
        assert!(d.next_block().unwrap().is_some());
        d.seek_ms(20_000).expect("seek");
        assert!(d.next_block().unwrap().is_some());
        // An Opus track goes through FFmpeg, via the loopback proxy.
        if crate::audio::decoder::ffmpeg_available() {
            let opus = format!("{ROOT_SCHEME}{}/item2.opus", server.id);
            let mut d = crate::audio::decoder::Decoder::open(std::path::Path::new(&opus), 0, None).expect("open opus");
            assert!(d.next_block().unwrap().is_some());
        }

        // A revoked token reads as "signed out".
        set_session(&server.id, &server.address, "revoked");
        let e = sync(&mut lib, &server.id, &mut |_| {}).unwrap_err();
        assert!(is_signed_out(&e), "{e:#}");
        set_session(&server.id, &server.address, &token);

        // The DLNA plugin route is found by address too.
        let plugin = crate::online::dlna::probe(addr).expect("plugin description");
        assert_eq!(plugin.default_label(), BADGE);
        sign_out(&server.address, &token);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
