// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! HTTP clients. There are two kinds of server, with different needs:
//!
//! * **Web services** (MusicBrainz, Cover Art Archive, iTunes, LRCLIB) are far
//!   away and sometimes slow, and MusicBrainz requires a user agent naming
//!   the application and a contact address.
//! * **Devices on your network** (Sonos and UPnP players, DLNA media servers)
//!   answer within milliseconds when they're there, so short timeouts keep
//!   the app responsive when one has been switched off.
//!
//! One shared client of each kind keeps connections pooled.

use std::sync::OnceLock;
use std::time::Duration;

/// Identifies Orpheus to web services, with the project's address as the
/// contact MusicBrainz asks for. The address comes from Cargo.toml.
pub const USER_AGENT: &str = concat!("Orpheus/", env!("CARGO_PKG_VERSION"), " ( ", env!("CARGO_PKG_REPOSITORY"), " )");

/// What DLNA media servers expect to see from a client.
pub const DLNA_USER_AGENT: &str = concat!("Orpheus/", env!("CARGO_PKG_VERSION"), " DLNADOC/1.50");

const WEB_CONNECT_TIMEOUT_SECS: u64 = 8;
const WEB_READ_TIMEOUT_SECS: u64 = 12;
const LAN_CONNECT_TIMEOUT_SECS: u64 = 4;
/// Long enough for a media server to start streaming a large file.
const LAN_READ_TIMEOUT_SECS: u64 = 20;

/// For web services: artwork and lyrics lookups.
pub fn web() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(WEB_CONNECT_TIMEOUT_SECS))
            .timeout_read(Duration::from_secs(WEB_READ_TIMEOUT_SECS))
            .user_agent(USER_AGENT)
            .build()
    })
}

/// For devices on the local network: players and media servers.
pub fn lan() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(LAN_CONNECT_TIMEOUT_SECS))
            .timeout_read(Duration::from_secs(LAN_READ_TIMEOUT_SECS))
            .user_agent(DLNA_USER_AGENT)
            .build()
    })
}

// ----------------------------------------------------------------------------
// Serving files over HTTP: Sonos and UPnP players fetch music from Orpheus,
// and FFmpeg reads SMB files through a loopback address. Both need byte
// ranges, because players and decoders seek by asking for part of the file.

pub const HTTP_OK: u16 = 200;
pub const HTTP_PARTIAL_CONTENT: u16 = 206;
pub const HTTP_NOT_FOUND: u16 = 404;

/// A `Range: bytes=a-b` value, clamped to the resource length. Handles open
/// ends ("500-") and suffixes ("-500": the last 500 bytes); only the first
/// range of a list is used, which is all players ask for.
pub fn byte_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let v = value.trim().strip_prefix("bytes=")?;
    let (a, b) = v.split(',').next()?.split_once('-')?;
    if len == 0 {
        return None;
    }
    let last = len - 1;
    let (a, b) = if a.trim().is_empty() {
        let n: u64 = b.trim().parse().ok()?;
        (len.saturating_sub(n), last)
    } else {
        let end = if b.trim().is_empty() { last } else { b.trim().parse::<u64>().ok()?.min(last) };
        (a.trim().parse().ok()?, end)
    };
    (a <= b && a < len).then_some((a, b))
}

/// An HTTP header for tiny_http. Names and values here are always ASCII.
pub fn header(name: &str, value: &str) -> tiny_http::Header {
    // Only fails for non-ASCII, which our own header names and values never are.
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("ASCII HTTP header")
}

/// Answer a request for `body` (of `len` bytes) whole or by range.
/// `start_at` positions the body at a byte offset for a range request.
/// Sonos wants a Content-Length, never chunked transfer, so neither is chunked.
pub fn respond_ranged<R: std::io::Read + Send + 'static>(
    req: tiny_http::Request,
    mut body: R,
    len: u64,
    mut headers: Vec<tiny_http::Header>,
    start_at: impl FnOnce(&mut R, u64) -> std::io::Result<()>,
) -> std::io::Result<()> {
    headers.push(header("Accept-Ranges", "bytes"));
    let range = req.headers().iter().find(|h| h.field.equiv("Range")).and_then(|h| byte_range(h.value.as_str(), len));
    match range {
        Some((a, b)) => {
            start_at(&mut body, a)?;
            let n = b - a + 1;
            headers.push(header("Content-Range", &format!("bytes {a}-{b}/{len}")));
            let resp = tiny_http::Response::new(tiny_http::StatusCode(HTTP_PARTIAL_CONTENT), headers, body.take(n), Some(n as usize), None);
            req.respond(resp.with_chunked_threshold(usize::MAX))
        }
        None => {
            let resp = tiny_http::Response::new(tiny_http::StatusCode(HTTP_OK), headers, body, Some(len as usize), None);
            req.respond(resp.with_chunked_threshold(usize::MAX))
        }
    }
}

/// Answer 404.
pub fn respond_not_found(req: tiny_http::Request) -> std::io::Result<()> {
    req.respond(tiny_http::Response::empty(HTTP_NOT_FOUND))
}

#[cfg(test)]
mod tests {
    #[test]
    fn byte_ranges() {
        use super::byte_range;
        assert_eq!(byte_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(byte_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(byte_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(byte_range("bytes=900-5000", 1000), Some((900, 999)));
        assert_eq!(byte_range("bytes=1000-", 1000), None);
        assert_eq!(byte_range("items=0-1", 1000), None);
        assert_eq!(byte_range("bytes=0-1", 0), None);
    }

    #[test]
    fn user_agent_names_the_project_for_musicbrainz() {
        assert!(super::USER_AGENT.contains("github.com/TenaciousGee/Orpheus"));
        assert!(super::USER_AGENT.starts_with("Orpheus/"));
    }
}
