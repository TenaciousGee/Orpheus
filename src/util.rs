// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Small, pure helpers used across the app. Each existed in several places
//! before; keeping one copy means one behaviour (and one set of tests).

use std::hash::{Hash, Hasher};
use std::path::Path;

pub const MS_PER_SEC: u64 = 1_000;
pub const SECS_PER_MIN: u64 = 60;
pub const SECS_PER_HOUR: u64 = 3_600;

/// A track length or position for people: "4:05", or "1:02:03" past an hour.
pub fn format_duration_ms(ms: u64) -> String {
    let s = ms / MS_PER_SEC;
    if s >= SECS_PER_HOUR {
        format!("{}:{:02}:{:02}", s / SECS_PER_HOUR, (s / SECS_PER_MIN) % SECS_PER_MIN, s % SECS_PER_MIN)
    } else {
        format!("{}:{:02}", s / SECS_PER_MIN, s % SECS_PER_MIN)
    }
}

/// UPnP's fixed "H:MM:SS" form, which always includes the hours.
pub fn format_hms_ms(ms: u64) -> String {
    let s = ms / MS_PER_SEC;
    format!("{}:{:02}:{:02}", s / SECS_PER_HOUR, (s / SECS_PER_MIN) % SECS_PER_MIN, s % SECS_PER_MIN)
}

/// A UPnP/DLNA time ("H:MM:SS", "M:SS", fractions of a second allowed) in
/// ms. Devices send "NOT_IMPLEMENTED" or nothing when they don't know: `None`.
pub fn parse_hms_ms(s: &str) -> Option<u64> {
    let parts: Vec<f64> = s.split(':').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    let secs = match parts.as_slice() {
        [h, m, s] => h * SECS_PER_HOUR as f64 + m * SECS_PER_MIN as f64 + s,
        [m, s] => m * SECS_PER_MIN as f64 + s,
        _ => return None,
    };
    (secs >= 0.0).then_some((secs * MS_PER_SEC as f64) as u64)
}

/// "1 song", "3 songs". English regular plurals only, which is all the app needs.
/// Works for any integer count (`usize` lengths and `u64` database counts).
pub fn plural<N: Copy + PartialEq + From<u8> + std::fmt::Display>(n: N, one: &str) -> String {
    format!("{n} {one}{}", if n == N::from(1) { "" } else { "s" })
}

/// Log a failure that the user doesn't need to hear about (a play count
/// that didn't save, say) and carry on. Use it instead of `let _ =`, so the
/// failure at least shows up in the log.
pub fn log_failure<T, E: std::fmt::Display>(context: &str, r: Result<T, E>) -> Option<T> {
    r.map_err(|e| log::warn!("{context}: {e:#}")).ok()
}

/// Read a file that may not exist yet (first run). A missing file gives
/// `None` quietly; any other failure is logged and also gives `None`, so
/// the caller starts from defaults.
pub fn read_optional(path: &Path) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            log::warn!("reading {}: {e}", path.display());
            None
        }
    }
}

/// Send a message to another thread that may already have finished.
///
/// A closed channel only ever means the receiver has gone: the app is
/// shutting down, or a network player's worker stopped after an error it has
/// already reported. There is nobody left to tell, so the message is dropped
/// (and noted in the debug log) rather than treated as a failure.
pub fn send_or_drop<T>(tx: &crossbeam_channel::Sender<T>, msg: T) {
    if tx.send(msg).is_err() {
        log::debug!("message dropped: its receiver has gone");
    }
}

/// A file's extension in lower case, or "" if it has none.
pub fn extension_lower(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// A stable file name for a cache entry: the hash of `key` plus an extension.
/// (Stable within a build of the standard library, which is all a cache needs.)
pub fn hashed_file_name(key: impl Hash, ext: &str) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut h);
    format!("{:016x}.{ext}", h.finish())
}

/// Seconds since the Unix epoch. A clock set before 1970 counts as 0, which
/// only affects "added" and "played" dates.
pub fn now_unix_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_naturally() {
        assert_eq!(format_duration_ms(245_500), "4:05");
        assert_eq!(format_duration_ms(3_723_000), "1:02:03");
        assert_eq!(format_hms_ms(245_500), "0:04:05");
        assert_eq!(parse_hms_ms("1:02:03.250"), Some(3_723_250));
        assert_eq!(parse_hms_ms("0:03:45"), Some(225_000));
        assert_eq!(parse_hms_ms("NOT_IMPLEMENTED"), None);
    }

    #[test]
    fn plurals_and_extensions() {
        assert_eq!(plural(1, "song"), "1 song");
        assert_eq!(plural(0, "song"), "0 songs");
        assert_eq!(extension_lower(Path::new("/a/B.FLAC")), "flac");
        assert_eq!(extension_lower(Path::new("/a/noext")), "");
        assert_eq!(hashed_file_name("x", "jpg"), hashed_file_name("x", "jpg"));
        assert_ne!(hashed_file_name("x", "jpg"), hashed_file_name("y", "jpg"));
    }
}
