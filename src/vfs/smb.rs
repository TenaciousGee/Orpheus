// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! SMB/CIFS shares through the system's libsmbclient (part of Samba).
//!
//! The library is loaded at run time, so Orpheus builds and runs without it;
//! SMB shares simply report that it is missing. It is installed on nearly
//! every Linux desktop already (KDE's and GNOME's own SMB support use it).
//!
//! libsmbclient's simple API keeps one global context and is not
//! thread-safe, so every call goes through a single lock. Reads are done in
//! large chunks to keep the lock short and the round trips few.

use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::OnceLock;

type AuthFn = extern "C" fn(*const c_char, *const c_char, *mut c_char, c_int, *mut c_char, c_int, *mut c_char, c_int);

#[repr(C)]
struct Timespec {
    sec: i64,
    nsec: i64,
}

/// `struct libsmb_file_info` (Samba 4.12+).
#[repr(C)]
struct FileInfo {
    size: u64,
    attrs: u16,
    uid: u32,
    gid: u32,
    btime: Timespec,
    mtime: Timespec,
    atime: Timespec,
    ctime: Timespec,
    name: *const c_char,
    short_name: *const c_char,
}

/// `struct smbc_dirent`, for servers or libraries without readdirplus.
#[repr(C)]
struct Dirent {
    smbc_type: c_uint,
    dirlen: c_uint,
    commentlen: c_uint,
    comment: *const c_char,
    namelen: c_uint,
    name: [c_char; 1],
}

const SMBC_DIR: c_uint = 7;
const SMBC_FILE: c_uint = 8;
const ATTR_DIRECTORY: u16 = 0x10;
const O_RDONLY: c_int = 0;

struct Api {
    _lib: libloading::Library,
    open: unsafe extern "C" fn(*const c_char, c_int, u32) -> c_int,
    read: unsafe extern "C" fn(c_int, *mut c_void, usize) -> isize,
    lseek: unsafe extern "C" fn(c_int, i64, c_int) -> i64,
    close: unsafe extern "C" fn(c_int) -> c_int,
    opendir: unsafe extern "C" fn(*const c_char) -> c_int,
    closedir: unsafe extern "C" fn(c_int) -> c_int,
    readdir: unsafe extern "C" fn(c_uint) -> *const Dirent,
    readdirplus: Option<unsafe extern "C" fn(c_uint) -> *const FileInfo>,
}

// The raw pointers are only used under the lock.
unsafe impl Send for Api {}

static API: OnceLock<Result<Mutex<Api>, String>> = OnceLock::new();

/// user, password, workgroup
type Signin = (String, String, String);

/// Sign-ins for "server/share" (or just "server").
static CREDS: OnceLock<RwLock<HashMap<String, Signin>>> = OnceLock::new();

fn creds() -> &'static RwLock<HashMap<String, Signin>> {
    CREDS.get_or_init(Default::default)
}

/// Remember the sign-in for a share URL such as `smb://nas/music/Albums`.
pub fn set_credentials(url: &str, user: &str, password: &str, workgroup: &str) {
    if let Some((server, share)) = server_share(url) {
        creds().write().insert(format!("{server}/{share}").to_lowercase(), (user.into(), password.into(), workgroup.into()));
        creds().write().entry(server.to_lowercase()).or_insert((user.into(), password.into(), workgroup.into()));
    }
}

/// ("nas", "music") from `smb://nas/music/...`.
pub fn server_share(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("smb://")?;
    let rest = rest.rsplit_once('@').map(|x| x.1).unwrap_or(rest);
    let mut it = rest.split('/');
    let server = it.next().filter(|s| !s.is_empty())?.to_string();
    let share = it.next().unwrap_or("").to_string();
    Some((server, share))
}

fn fill(dst: *mut c_char, len: c_int, s: &str) {
    if dst.is_null() || len <= 0 {
        return;
    }
    let bytes = s.as_bytes();
    let n = bytes.len().min(len as usize - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr() as *const c_char, dst, n);
        *dst.add(n) = 0;
    }
}

extern "C" fn auth(
    srv: *const c_char,
    shr: *const c_char,
    wg: *mut c_char,
    wglen: c_int,
    un: *mut c_char,
    unlen: c_int,
    pw: *mut c_char,
    pwlen: c_int,
) {
    let s = |p: *const c_char| if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().to_lowercase() };
    let (server, share) = (s(srv), s(shr));
    let map = creds().read();
    let found = map.get(&format!("{server}/{share}")).or_else(|| map.get(&server));
    if let Some((u, p, w)) = found {
        fill(un, unlen, u);
        fill(pw, pwlen, p);
        if !w.is_empty() {
            fill(wg, wglen, w);
        }
    }
}

fn api() -> io::Result<&'static Mutex<Api>> {
    let r = API.get_or_init(|| unsafe {
        let lib = ["libsmbclient.so.0", "libsmbclient.so"].iter().find_map(|n| libloading::Library::new(n).ok()).ok_or_else(|| {
            "libsmbclient is not installed (it comes with Samba: e.g. the libsmbclient or samba-client package)".to_string()
        })?;
        macro_rules! sym {
            ($n:literal) => {
                *lib.get(concat!($n, "\0").as_bytes()).map_err(|e| format!("libsmbclient: {e}"))?
            };
        }
        let init: unsafe extern "C" fn(AuthFn, c_int) -> c_int = sym!("smbc_init");
        let api = Api {
            open: sym!("smbc_open"),
            read: sym!("smbc_read"),
            lseek: sym!("smbc_lseek"),
            close: sym!("smbc_close"),
            opendir: sym!("smbc_opendir"),
            closedir: sym!("smbc_closedir"),
            readdir: sym!("smbc_readdir"),
            readdirplus: lib.get(b"smbc_readdirplus\0").ok().map(|s| *s),
            _lib: lib,
        };
        if init(auth, 0) < 0 {
            return Err(format!("libsmbclient failed to start: {}", io::Error::last_os_error()));
        }
        Ok(Mutex::new(api))
    });
    r.as_ref().map_err(|e| io::Error::new(io::ErrorKind::Unsupported, e.clone()))
}

/// Whether SMB support is usable, with the reason if not.
pub fn available() -> Result<(), String> {
    api().map(|_| ()).map_err(|e| e.to_string())
}

fn c(url: &str) -> io::Result<CString> {
    CString::new(url).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad SMB path"))
}

// errno values libsmbclient reports (Linux numbering).
const EPERM: i32 = 1;
const ENOENT: i32 = 2;
const EACCES: i32 = 13;
const ECONNREFUSED: i32 = 111;
const ETIMEDOUT: i32 = 110;
const EHOSTUNREACH: i32 = 113;

/// What an errno means for someone connecting to a share.
fn explain_errno(errno: Option<i32>) -> Option<&'static str> {
    match errno? {
        EACCES | EPERM => Some("access denied: check the user name and password"),
        ENOENT => Some("not found"),
        ETIMEDOUT | EHOSTUNREACH | ECONNREFUSED => Some("the server can't be reached"),
        _ => None,
    }
}

fn last_err(what: &str, url: &str) -> io::Error {
    let e = io::Error::last_os_error();
    let msg = explain_errno(e.raw_os_error()).map_or_else(|| e.to_string(), str::to_string);
    io::Error::new(e.kind(), format!("{what} {url}: {msg}"))
}

pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub mtime: i64,
}

/// List a directory (or a share's top level).
pub fn list_dir(url: &str) -> io::Result<Vec<DirEntry>> {
    let api = api()?.lock();
    let cu = c(url)?;
    let dh = unsafe { (api.opendir)(cu.as_ptr()) };
    if dh < 0 {
        return Err(last_err("can't open", url));
    }
    let mut out = Vec::new();
    unsafe {
        if let Some(plus) = api.readdirplus {
            loop {
                let fi = plus(dh as c_uint);
                if fi.is_null() {
                    break;
                }
                let fi = &*fi;
                if fi.name.is_null() {
                    continue;
                }
                let name = CStr::from_ptr(fi.name).to_string_lossy().into_owned();
                out.push(DirEntry { name, is_dir: fi.attrs & ATTR_DIRECTORY != 0, mtime: fi.mtime.sec });
            }
        } else {
            loop {
                let d = (api.readdir)(dh as c_uint);
                if d.is_null() {
                    break;
                }
                let d = &*d;
                if d.smbc_type != SMBC_DIR && d.smbc_type != SMBC_FILE {
                    continue;
                }
                let name = CStr::from_ptr(d.name.as_ptr()).to_string_lossy().into_owned();
                out.push(DirEntry { name, is_dir: d.smbc_type == SMBC_DIR, mtime: 0 });
            }
        }
        (api.closedir)(dh);
    }
    out.retain(|e| e.name != "." && e.name != "..");
    Ok(out)
}

const CHUNK: usize = 512 * 1024;

/// A read-only, seekable file on a share.
pub struct SmbFile {
    fd: c_int,
    len: u64,
    pos: u64,
    buf: Vec<u8>,
    buf_start: u64,
}

impl SmbFile {
    /// Open a file on a share for reading, with the saved sign-in.
    pub fn open(url: &str) -> io::Result<SmbFile> {
        let api = api()?.lock();
        let cu = c(url)?;
        let fd = unsafe { (api.open)(cu.as_ptr(), O_RDONLY, 0) };
        if fd < 0 {
            return Err(last_err("can't open", url));
        }
        let len = unsafe { (api.lseek)(fd, 0, 2) };
        if len < 0 {
            unsafe { (api.close)(fd) };
            return Err(last_err("can't read", url));
        }
        Ok(SmbFile { fd, len: len as u64, pos: 0, buf: Vec::new(), buf_start: 0 })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    fn fill(&mut self) -> io::Result<()> {
        let api = api()?.lock();
        if unsafe { (api.lseek)(self.fd, self.pos as i64, 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let want = CHUNK.min((self.len - self.pos) as usize);
        self.buf.resize(want, 0);
        let mut got = 0;
        while got < want {
            let n = unsafe { (api.read)(self.fd, self.buf[got..].as_mut_ptr() as *mut c_void, want - got) };
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            if n == 0 {
                break;
            }
            got += n as usize;
        }
        self.buf.truncate(got);
        self.buf_start = self.pos;
        Ok(())
    }
}

impl Read for SmbFile {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || out.is_empty() {
            return Ok(0);
        }
        let in_buf = self.pos >= self.buf_start && self.pos < self.buf_start + self.buf.len() as u64;
        if !in_buf {
            self.fill()?;
            if self.buf.is_empty() {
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

impl Seek for SmbFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::End(d) => self.len as i64 + d,
            SeekFrom::Current(d) => self.pos as i64 + d,
        };
        if p < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before start"));
        }
        self.pos = p as u64;
        Ok(self.pos)
    }
}

impl Drop for SmbFile {
    fn drop(&mut self) {
        if let Ok(api) = api() {
            unsafe { (api.lock().close)(self.fd) };
        }
    }
}
