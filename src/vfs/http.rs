// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! A seekable reader over HTTP, for tracks on DLNA/UPnP media servers and
//! Jellyfin (which also needs an `Authorization` header on each request).
//!
//! Reads are fetched with Range requests in growing chunks (small at first so
//! a track starts quickly, larger while playing through). Servers that ignore
//! Range get one sequential stream, restarted only when the decoder seeks
//! backwards.

use std::io::{self, Read, Seek, SeekFrom};

/// The first request after opening or seeking: small, so playback starts quickly.
const FIRST_CHUNK_BYTES: u64 = 256 * 1024;
/// Reading straight through, each request doubles up to this.
const MAX_CHUNK_BYTES: u64 = 4 * 1024 * 1024;
/// For servers without Range support: how much to read per refill.
const STREAM_REFILL_BYTES: u64 = MAX_CHUNK_BYTES / 4;
const HTTP_PARTIAL_CONTENT: u16 = 206;

fn agent() -> &'static ureq::Agent {
    crate::net::lan()
}

pub struct HttpReader {
    url: String,
    /// Sent as the `Authorization` header with every request, if set.
    authorization: Option<String>,
    len: Option<u64>,
    pos: u64,
    buf: Vec<u8>,
    buf_start: u64,
    chunk: u64,
    /// For servers without Range support: the open body and its position.
    stream: Option<(u64, Box<dyn Read + Send + Sync>)>,
    ranges: bool,
}

fn io_err(e: ureq::Error) -> io::Error {
    match e {
        ureq::Error::Status(code, _) => io::Error::other(format!("server replied HTTP {code}")),
        ureq::Error::Transport(t) => io::Error::new(io::ErrorKind::ConnectionRefused, format!("the server can't be reached: {t}")),
    }
}

impl HttpReader {
    /// Open a URL for reading. The first chunk is fetched now, so a URL that
    /// doesn't work fails here rather than on the first read.
    pub fn open(url: &str) -> io::Result<HttpReader> {
        Self::open_authorized(url, None)
    }

    /// As [`HttpReader::open`], sending `authorization` with each request.
    pub fn open_authorized(url: &str, authorization: Option<String>) -> io::Result<HttpReader> {
        let mut r = HttpReader {
            url: url.to_string(),
            authorization,
            len: None,
            pos: 0,
            buf: Vec::new(),
            buf_start: 0,
            chunk: FIRST_CHUNK_BYTES,
            stream: None,
            ranges: true,
        };
        r.fetch()?;
        Ok(r)
    }

    /// The total size, once the server has said.
    pub fn len(&self) -> Option<u64> {
        self.len
    }

    fn get(&self) -> ureq::Request {
        request(&self.url, self.authorization.as_deref())
    }

    fn fetch(&mut self) -> io::Result<()> {
        if !self.ranges {
            return self.fetch_stream();
        }
        let end = self.pos + self.chunk - 1;
        let resp = self.get().set("Range", &format!("bytes={}-{}", self.pos, end)).call().map_err(io_err)?;
        if resp.status() == HTTP_PARTIAL_CONTENT {
            if let Some(total) = resp.header("Content-Range").and_then(|v| v.rsplit('/').next()).and_then(|t| t.trim().parse().ok()) {
                self.len = Some(total);
            }
            let mut v = Vec::with_capacity(self.chunk as usize);
            resp.into_reader().take(self.chunk).read_to_end(&mut v)?;
            self.buf = v;
            self.buf_start = self.pos;
            // Reading straight through: ask for more each time.
            self.chunk = (self.chunk * 2).min(MAX_CHUNK_BYTES);
            return Ok(());
        }
        // 200: the server ignored the range and is sending the whole file.
        self.ranges = false;
        self.len = resp.header("Content-Length").and_then(|v| v.parse().ok());
        self.stream = Some((0, Box::new(resp.into_reader())));
        self.fetch_stream()
    }

    fn fetch_stream(&mut self) -> io::Result<()> {
        let restart = match &self.stream {
            Some((p, _)) => *p > self.pos,
            None => true,
        };
        if restart {
            let resp = self.get().call().map_err(io_err)?;
            self.stream = Some((0, Box::new(resp.into_reader())));
        }
        let (p, s) = self.stream.as_mut().expect("a stream was opened above if there wasn't one");
        // Skip forward to the wanted position.
        if *p < self.pos {
            let skipped = io::copy(&mut s.take(self.pos - *p), &mut io::sink())?;
            *p += skipped;
        }
        let mut v = Vec::with_capacity(STREAM_REFILL_BYTES as usize);
        s.take(STREAM_REFILL_BYTES).read_to_end(&mut v)?;
        self.buf_start = *p;
        *p += v.len() as u64;
        self.buf = v;
        Ok(())
    }
}

impl Read for HttpReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.len.is_some_and(|l| self.pos >= l) {
            return Ok(0);
        }
        let in_buf = self.pos >= self.buf_start && self.pos < self.buf_start + self.buf.len() as u64;
        if !in_buf {
            self.fetch()?;
            if self.buf.is_empty() || self.pos < self.buf_start || self.pos >= self.buf_start + self.buf.len() as u64 {
                return Ok(0);
            }
        }
        let off = (self.pos - self.buf_start) as usize;
        let n = out.len().min(self.buf.len() - off);
        out[..n].copy_from_slice(&self.buf[off..off + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for HttpReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::End(d) => self.len.ok_or_else(|| io::Error::other("length unknown"))? as i64 + d,
            SeekFrom::Current(d) => self.pos as i64 + d,
        };
        if p < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before start"));
        }
        let p = p as u64;
        // A jump (rather than reading on) starts small again, so seeking is quick.
        let near = p >= self.buf_start && p <= self.buf_start + self.buf.len() as u64;
        if !near {
            self.chunk = FIRST_CHUNK_BYTES;
        }
        self.pos = p;
        Ok(p)
    }
}

/// A GET request, with the `Authorization` header if one is given.
fn request(url: &str, authorization: Option<&str>) -> ureq::Request {
    let r = agent().get(url);
    match authorization {
        Some(a) => r.set("Authorization", a),
        None => r,
    }
}

/// Fetch a small resource (cover art) in one go.
pub fn get_bytes(url: &str, limit: u64) -> io::Result<Vec<u8>> {
    get_bytes_authorized(url, None, limit)
}

/// As [`get_bytes`], sending `authorization` with the request.
pub fn get_bytes_authorized(url: &str, authorization: Option<&str>, limit: u64) -> io::Result<Vec<u8>> {
    let resp = request(url, authorization).call().map_err(io_err)?;
    let mut v = Vec::new();
    resp.into_reader().take(limit).read_to_end(&mut v)?;
    Ok(v)
}
