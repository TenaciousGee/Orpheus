// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! A seekable reader over HTTP, for tracks on DLNA/UPnP media servers.
//!
//! Reads are fetched with Range requests in growing chunks (small at first so
//! a track starts quickly, larger while playing through). Servers that ignore
//! Range get one sequential stream, restarted only when the decoder seeks
//! backwards.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::OnceLock;
use std::time::Duration;

const FIRST: u64 = 256 * 1024;
const MAX: u64 = 4 * 1024 * 1024;

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout_read(Duration::from_secs(20))
            .user_agent(concat!("Orpheus/", env!("CARGO_PKG_VERSION"), " DLNADOC/1.50"))
            .build()
    })
}

pub struct HttpReader {
    url: String,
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
    pub fn open(url: &str) -> io::Result<HttpReader> {
        let mut r =
            HttpReader { url: url.to_string(), len: None, pos: 0, buf: Vec::new(), buf_start: 0, chunk: FIRST, stream: None, ranges: true };
        r.fetch()?;
        Ok(r)
    }

    pub fn len(&self) -> Option<u64> {
        self.len
    }

    fn fetch(&mut self) -> io::Result<()> {
        if !self.ranges {
            return self.fetch_stream();
        }
        let end = self.pos + self.chunk - 1;
        let resp = agent().get(&self.url).set("Range", &format!("bytes={}-{}", self.pos, end)).call().map_err(io_err)?;
        if resp.status() == 206 {
            if let Some(total) = resp.header("Content-Range").and_then(|v| v.rsplit('/').next()).and_then(|t| t.trim().parse().ok()) {
                self.len = Some(total);
            }
            let mut v = Vec::with_capacity(self.chunk as usize);
            resp.into_reader().take(self.chunk).read_to_end(&mut v)?;
            self.buf = v;
            self.buf_start = self.pos;
            // Reading straight through: ask for more each time.
            self.chunk = (self.chunk * 2).min(MAX);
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
            let resp = agent().get(&self.url).call().map_err(io_err)?;
            self.stream = Some((0, Box::new(resp.into_reader())));
        }
        let (p, s) = self.stream.as_mut().unwrap();
        // Skip forward to the wanted position.
        if *p < self.pos {
            let skipped = io::copy(&mut s.take(self.pos - *p), &mut io::sink())?;
            *p += skipped;
        }
        let mut v = Vec::with_capacity(MAX as usize / 4);
        s.take(MAX / 4).read_to_end(&mut v)?;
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
            self.chunk = FIRST;
        }
        self.pos = p;
        Ok(p)
    }
}

/// Fetch a small resource (cover art) in one go.
pub fn get_bytes(url: &str, limit: u64) -> io::Result<Vec<u8>> {
    let resp = agent().get(url).call().map_err(io_err)?;
    let mut v = Vec::new();
    resp.into_reader().take(limit).read_to_end(&mut v)?;
    Ok(v)
}
