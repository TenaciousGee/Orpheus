// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! One way to open music wherever it lives: local files, tracks on DLNA/UPnP
//! media servers (`http://…`), SMB shares (`smb://server/share/…`) and
//! Jellyfin servers (`jellyfin://<server id>/<item id>.<ext>`, fetched over
//! HTTP with the user's sign-in; see [`crate::online::jellyfin`]).
//!
//! Library paths keep their URL form, so everything above this layer (the
//! decoder, tag reader, waveform, artwork, Sonos streaming) works the same for
//! all of them.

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
    Jellyfin,
}

/// Which kind of location a path is: local, HTTP(S), SMB or Jellyfin.
pub fn kind(p: &Path) -> Kind {
    let s = p.as_os_str().as_encoded_bytes();
    if s.starts_with(b"smb://") {
        Kind::Smb
    } else if s.starts_with(b"http://") || s.starts_with(b"https://") {
        Kind::Http
    } else if s.starts_with(crate::online::jellyfin::ROOT_SCHEME.as_bytes()) {
        Kind::Jellyfin
    } else {
        Kind::Local
    }
}

/// Is the file on the network (slow to read, may be unavailable)?
pub fn is_remote(p: &Path) -> bool {
    kind(p) != Kind::Local
}

/// Does the file sit in a folder that can be looked in, for a cover image or
/// lyrics beside it? (Media servers only offer the tracks themselves.)
pub fn has_folder(p: &Path) -> bool {
    matches!(kind(p), Kind::Local | Kind::Smb)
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

/// Open any supported location for reading and seeking.
pub fn open(p: &Path) -> io::Result<Media> {
    match kind(p) {
        Kind::Local => {
            let f = File::open(p)?;
            let len = f.metadata()?.len();
            Ok(Media::Local(f, len))
        }
        Kind::Http => Ok(Media::Http(http::HttpReader::open(&text(p))?)),
        Kind::Smb => Ok(Media::Smb(smb::SmbFile::open(&text(p))?)),
        Kind::Jellyfin => {
            let (url, authorization) = crate::online::jellyfin::stream_request(&text(p))?;
            Ok(Media::Http(http::HttpReader::open_authorized(&url, Some(authorization))?))
        }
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

/// `read` is for small files: cue sheets, lyrics, cover images. Anything
/// bigger is refused rather than pulled across the network whole.
const MAX_SMALL_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Tag reading over the network: one round trip covers most tag blocks.
const TAG_READ_BUFFER_BYTES: usize = 64 * 1024;

/// Read a whole (small) file: cue sheets, lyrics, cover images.
pub fn read(p: &Path) -> io::Result<Vec<u8>> {
    match kind(p) {
        Kind::Local => std::fs::read(p),
        Kind::Http => http::get_bytes(&text(p), MAX_SMALL_FILE_BYTES),
        Kind::Jellyfin => {
            let (url, authorization) = crate::online::jellyfin::stream_request(&text(p))?;
            http::get_bytes_authorized(&url, Some(&authorization), MAX_SMALL_FILE_BYTES)
        }
        Kind::Smb => {
            let mut f = smb::SmbFile::open(&text(p))?;
            if f.len() > MAX_SMALL_FILE_BYTES {
                return Err(io::Error::other(format!("{} is too large to read whole", p.display())));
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
        Kind::Http | Kind::Jellyfin => Err(io::Error::new(io::ErrorKind::Unsupported, "can't list a media server like a folder")),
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
    let reader = io::BufReader::with_capacity(TAG_READ_BUFFER_BYTES, open(p)?);
    let probe = lofty::probe::Probe::new(reader);
    let probe = match lofty::file::FileType::from_ext(crate::util::extension_lower(p)) {
        Some(ft) => probe.set_file_type(ft),
        None => probe.guess_file_type()?,
    };
    Ok(probe.read()?)
}

// ----------------------------------------------------------------------------
// Loopback proxy, so FFmpeg (WavPack, APE, Opus…) can read SMB and Jellyfin
// files: it gets a 127.0.0.1 URL with Range support instead of a path it
// couldn't open (or a server URL that would need the user's sign-in).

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
        let Some(path) = id.and_then(|id| proxy()?.files.lock().get(&id).cloned()) else { return crate::net::respond_not_found(req) };
        let f = open(&path)?;
        let len = f.len().ok_or_else(|| io::Error::other("unknown length"))?;
        crate::net::respond_ranged(req, f, len, Vec::new(), |f, a| f.seek(SeekFrom::Start(a)).map(|_| ()))
    }

    /// A loopback URL FFmpeg can read the file from (it can't read smb:// itself).
    pub fn url(p: &Path) -> Option<String> {
        use std::hash::{Hash, Hasher};
        let px = proxy()?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        p.hash(&mut h);
        let id = h.finish() >> 1;
        px.files.lock().insert(id, p.to_path_buf());
        let ext = crate::util::extension_lower(p);
        let ext = if ext.is_empty() { "bin".to_string() } else { ext };
        Some(format!("http://127.0.0.1:{}/f/{id}.{ext}", px.port))
    }
}

/// Something FFmpeg can open: the path itself, the media server URL, or a
/// loopback URL for an SMB or Jellyfin file.
pub fn ffmpeg_input(p: &Path) -> std::ffi::OsString {
    match kind(p) {
        Kind::Smb | Kind::Jellyfin => proxy::url(p).map(Into::into).unwrap_or_else(|| p.as_os_str().to_owned()),
        Kind::Local | Kind::Http => p.as_os_str().to_owned(),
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
