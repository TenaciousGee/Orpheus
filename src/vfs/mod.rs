// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! One way to open music wherever it lives: local files, tracks on DLNA/UPnP
//! media servers (`http://…`) and SMB shares (`smb://server/share/…`).
//!
//! Library paths keep their URL form, so everything above this layer (the
//! decoder, tag reader, waveform, artwork, Sonos streaming) works the same for
//! all three.

pub mod http;
pub mod smb;

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Where a path points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Local,
    Http,
    Smb,
}

pub fn kind(p: &Path) -> Kind {
    let s = p.as_os_str().as_encoded_bytes();
    if s.starts_with(b"smb://") {
        Kind::Smb
    } else if s.starts_with(b"http://") || s.starts_with(b"https://") {
        Kind::Http
    } else {
        Kind::Local
    }
}

pub fn is_remote(p: &Path) -> bool {
    kind(p) != Kind::Local
}

/// Text form of a path or URL.
pub fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// An open, seekable, read-only file from any source.
pub enum Media {
    Local(File, u64),
    Http(http::HttpReader),
    Smb(smb::SmbFile),
}

impl Media {
    pub fn len(&self) -> Option<u64> {
        match self {
            Media::Local(_, l) => Some(*l),
            Media::Http(h) => h.len(),
            Media::Smb(s) => Some(s.len()),
        }
    }
}

pub fn open(p: &Path) -> io::Result<Media> {
    match kind(p) {
        Kind::Local => {
            let f = File::open(p)?;
            let len = f.metadata()?.len();
            Ok(Media::Local(f, len))
        }
        Kind::Http => Ok(Media::Http(http::HttpReader::open(&text(p))?)),
        Kind::Smb => Ok(Media::Smb(smb::SmbFile::open(&text(p))?)),
    }
}

impl Read for Media {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Media::Local(f, _) => f.read(b),
            Media::Http(h) => h.read(b),
            Media::Smb(s) => s.read(b),
        }
    }
}

impl Seek for Media {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        match self {
            Media::Local(f, _) => f.seek(to),
            Media::Http(h) => h.seek(to),
            Media::Smb(s) => s.seek(to),
        }
    }
}

impl symphonia::core::io::MediaSource for Media {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        self.len()
    }
}

/// Read a whole (small) file: cue sheets, lyrics, cover images.
pub fn read(p: &Path) -> io::Result<Vec<u8>> {
    match kind(p) {
        Kind::Local => std::fs::read(p),
        Kind::Http => http::get_bytes(&text(p), 32 * 1024 * 1024),
        Kind::Smb => {
            let mut f = smb::SmbFile::open(&text(p))?;
            if f.len() > 64 * 1024 * 1024 {
                return Err(io::Error::other("file too large"));
            }
            let mut v = Vec::with_capacity(f.len() as usize);
            f.read_to_end(&mut v)?;
            Ok(v)
        }
    }
}

pub struct Entry {
    pub path: PathBuf,
    pub is_dir: bool,
    pub mtime: i64,
}

/// Directory listing for local folders and SMB shares.
pub fn list_dir(p: &Path) -> io::Result<Vec<Entry>> {
    match kind(p) {
        Kind::Local => Ok(std::fs::read_dir(p)?
            .flatten()
            .map(|e| {
                let path = e.path();
                let md = std::fs::metadata(&path).ok();
                Entry {
                    is_dir: md.as_ref().is_some_and(|m| m.is_dir()),
                    mtime: md
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_secs() as i64),
                    path,
                }
            })
            .collect()),
        Kind::Smb => {
            let base = text(p);
            let base = base.trim_end_matches('/');
            Ok(smb::list_dir(base)?
                .into_iter()
                .map(|e| Entry { path: PathBuf::from(format!("{base}/{}", e.name)), is_dir: e.is_dir, mtime: e.mtime })
                .collect())
        }
        Kind::Http => Err(io::Error::new(io::ErrorKind::Unsupported, "can't list a media server like a folder")),
    }
}

/// Every file under an SMB folder, with modification times. Hidden and
/// system folders (`.snapshot`, `#recycle`, `@eaDir`…) are skipped.
pub fn walk_smb(root: &Path, out: &mut Vec<(PathBuf, i64)>) -> io::Result<()> {
    let mut stack = vec![root.to_path_buf()];
    let mut first = true;
    while let Some(dir) = stack.pop() {
        let entries = match list_dir(&dir) {
            Ok(v) => v,
            // The share itself must be reachable; a single unreadable folder is skipped.
            Err(e) if first => return Err(e),
            Err(e) => {
                log::warn!("{}: {e}", dir.display());
                continue;
            }
        };
        first = false;
        for e in entries {
            let name = e.path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with('.') || name.starts_with('#') || name.starts_with('@') || name.starts_with('$') {
                continue;
            }
            if e.is_dir {
                stack.push(e.path);
            } else {
                out.push((e.path, e.mtime));
            }
        }
    }
    Ok(())
}

/// Read tags from any source.
pub fn read_tags(p: &Path) -> anyhow::Result<lofty::file::TaggedFile> {
    if kind(p) == Kind::Local {
        return Ok(lofty::read_from_path(p)?);
    }
    let reader = io::BufReader::with_capacity(64 * 1024, open(p)?);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
    let probe = lofty::probe::Probe::new(reader);
    let probe = match lofty::file::FileType::from_ext(ext) {
        Some(ft) => probe.set_file_type(ft),
        None => probe.guess_file_type()?,
    };
    Ok(probe.read()?)
}

// ----------------------------------------------------------------------------
// Loopback proxy, so FFmpeg (WavPack, APE, Opus…) can read SMB files: it gets
// a 127.0.0.1 URL with Range support instead of a path it couldn't open.

mod proxy {
    use super::*;
    use parking_lot::Mutex;
    use std::collections::HashMap;
    use std::sync::OnceLock;

    struct Proxy {
        port: u16,
        files: Mutex<HashMap<u64, PathBuf>>,
    }

    fn proxy() -> Option<&'static Proxy> {
        static P: OnceLock<Option<Proxy>> = OnceLock::new();
        P.get_or_init(|| {
            let server = tiny_http::Server::http("127.0.0.1:0").ok()?;
            let port = server.server_addr().to_ip()?.port();
            std::thread::spawn(move || {
                for req in server.incoming_requests() {
                    std::thread::spawn(move || {
                        if let Err(e) = serve(req) {
                            log::debug!("vfs proxy: {e}");
                        }
                    });
                }
            });
            Some(Proxy { port, files: Mutex::new(HashMap::new()) })
        })
        .as_ref()
    }

    fn serve(req: tiny_http::Request) -> io::Result<()> {
        let id: Option<u64> = req.url().trim_start_matches("/f/").split(['.', '/']).next().and_then(|s| s.parse().ok());
        let path = id.and_then(|id| proxy()?.files.lock().get(&id).cloned());
        let Some(path) = path else { return req.respond(tiny_http::Response::empty(404)) };
        let mut f = open(&path)?;
        let len = f.len().unwrap_or(0);
        let range = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("Range"))
            .and_then(|h| h.value.as_str().strip_prefix("bytes=").map(str::to_string))
            .and_then(|r| {
                let (a, b) = r.split_once('-')?;
                let a: u64 = a.trim().parse().ok()?;
                let b: u64 = b.trim().parse().unwrap_or(len.saturating_sub(1));
                (a < len).then_some((a, b.min(len - 1)))
            });
        let hdr = |k: &str, v: &str| tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap();
        match range {
            Some((a, b)) => {
                f.seek(SeekFrom::Start(a))?;
                let n = b - a + 1;
                let headers = vec![hdr("Accept-Ranges", "bytes"), hdr("Content-Range", &format!("bytes {a}-{b}/{len}"))];
                req.respond(tiny_http::Response::new(tiny_http::StatusCode(206), headers, f.take(n), Some(n as usize), None))
            }
            None => {
                let headers = vec![hdr("Accept-Ranges", "bytes")];
                req.respond(tiny_http::Response::new(tiny_http::StatusCode(200), headers, f, Some(len as usize), None))
            }
        }
    }

    pub fn url(p: &Path) -> Option<String> {
        use std::hash::{Hash, Hasher};
        let px = proxy()?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        p.hash(&mut h);
        let id = h.finish() >> 1;
        px.files.lock().insert(id, p.to_path_buf());
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("bin");
        Some(format!("http://127.0.0.1:{}/f/{id}.{ext}", px.port))
    }
}

/// Something FFmpeg can open: the path itself, the media server URL, or a
/// loopback URL for an SMB file.
pub fn ffmpeg_input(p: &Path) -> std::ffi::OsString {
    match kind(p) {
        Kind::Smb => proxy::url(p).map(Into::into).unwrap_or_else(|| p.as_os_str().to_owned()),
        _ => p.as_os_str().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a share: ORPHEUS_SMB_TEST="smb://host/share user password".
    #[test]
    #[ignore]
    fn smb_share_lists_reads_and_decodes() {
        let Ok(spec) = std::env::var("ORPHEUS_SMB_TEST") else { return };
        let mut it = spec.split_whitespace();
        let (url, user, pass) = (it.next().unwrap(), it.next().unwrap_or(""), it.next().unwrap_or(""));
        smb::set_credentials(url, user, pass, "");
        let mut files = Vec::new();
        walk_smb(Path::new(url), &mut files).expect("walk");
        eprintln!("SMB files: {}", files.len());
        let flac = files.iter().find(|(p, _)| p.extension().is_some_and(|e| e == "flac")).expect("a flac").0.clone();
        assert!(files.iter().all(|(_, mt)| *mt > 0), "listing gives modification times");
        let tags = read_tags(&flac).expect("tags");
        use lofty::prelude::*;
        assert!(tags.properties().duration().as_secs() > 10);
        assert!(!tags.primary_tag().unwrap().title().unwrap_or_default().is_empty());
        let mut d = crate::audio::decoder::Decoder::open(&flac, 0, None).expect("decode");
        assert_eq!(d.spec().rate, 48_000);
        let mut got = 0;
        while got < 48_000 * 2 * 3 {
            got += d.next_block().unwrap().expect("samples").len();
        }
        d.seek_ms(20_000).expect("seek");
        assert!(d.next_block().unwrap().is_some());
        let cover = crate::online::artwork::folder_image(flac.parent().unwrap()).expect("cover.jpg");
        assert!(cover.len() > 1000);
        eprintln!("decoded {got} samples, cover {} bytes", cover.len());
    }
}
