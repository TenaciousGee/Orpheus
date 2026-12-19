// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Lyrics: sidecar `.lrc` files, embedded tags, cache, and LRCLIB lookup.
//!
//! Local sources are tried first (sidecar, then tags, then the cache); LRCLIB
//! is only asked when the user enables it or presses search.

use crate::config::Cache;
use crate::model::Track;
use crate::util::MS_PER_SEC;
use anyhow::{anyhow, Context, Result};
use std::path::PathBuf;

const LRCLIB_GET_URL: &str = "https://lrclib.net/api/get";
const LRCLIB_SEARCH_URL: &str = "https://lrclib.net/api/search";
const HTTP_NOT_FOUND: u16 = 404;
const MS_PER_MIN: u64 = 60_000;

/// Shown in the lyrics pane as where the words came from.
pub const SOURCE_SIDECAR: &str = "Local .lrc";
pub const SOURCE_EMBEDDED: &str = "Embedded";
pub const SOURCE_LRCLIB: &str = "LRCLIB";
pub const SOURCE_LRCLIB_CACHED: &str = "LRCLIB (cached)";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lyrics {
    /// Time-stamped lines (ms, text); empty if only plain lyrics exist.
    pub synced: Vec<(u64, String)>,
    pub plain: String,
    pub source: String,
}

impl Lyrics {
    pub fn is_empty(&self) -> bool {
        self.synced.is_empty() && self.plain.trim().is_empty()
    }

    /// The lyric lines as shown, without timestamps.
    pub fn lines(&self) -> Vec<String> {
        if self.synced.is_empty() {
            self.plain.lines().map(|s| s.to_string()).collect()
        } else {
            self.synced.iter().map(|(_, s)| s.clone()).collect()
        }
    }

    /// Index of the line being sung at `ms`.
    pub fn current_line(&self, ms: u64) -> Option<usize> {
        if self.synced.is_empty() {
            return None;
        }
        match self.synced.binary_search_by(|(t, _)| t.cmp(&ms)) {
            Ok(i) => Some(i),
            Err(0) => None,
            Err(i) => Some(i - 1),
        }
    }
}

/// Parse LRC (`[mm:ss.xx]text`, multiple stamps per line allowed, `[offset:+/-ms]`).
pub fn parse_lrc(text: &str) -> Lyrics {
    let mut synced = Vec::new();
    let mut plain = Vec::new();
    let mut offset: i64 = 0;
    for line in text.lines() {
        let mut rest = line.trim();
        let mut stamps = Vec::new();
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else { break };
            let tag = &rest[1..end];
            if let Some(o) = tag.strip_prefix("offset:") {
                offset = o.trim().parse().unwrap_or(0);
            } else if let Some(ms) = parse_stamp(tag) {
                stamps.push(ms);
            }
            rest = &rest[end + 1..];
        }
        if stamps.is_empty() {
            if !line.trim_start().starts_with('[') {
                plain.push(line.to_string());
            }
        } else {
            for s in stamps {
                synced.push(((s as i64 - offset).max(0) as u64, rest.trim().to_string()));
            }
        }
    }
    synced.sort_by_key(|(t, _)| *t);
    let plain = if synced.is_empty() { plain.join("\n") } else { synced.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>().join("\n") };
    Lyrics { synced, plain, source: String::new() }
}

fn parse_stamp(s: &str) -> Option<u64> {
    let (m, rest) = s.split_once(':')?;
    let m: u64 = m.trim().parse().ok()?;
    let (sec, frac) = rest.split_once(['.', ':']).unwrap_or((rest, "0"));
    let sec: u64 = sec.trim().parse().ok()?;
    // Tenths, hundredths or thousandths of a second.
    let frac_ms = match frac.len() {
        1 => frac.parse::<u64>().ok()? * 100,
        2 => frac.parse::<u64>().ok()? * 10,
        _ => frac.get(..3)?.parse::<u64>().ok()?,
    };
    Some(m * MS_PER_MIN + sec * MS_PER_SEC + frac_ms)
}

fn cache_file(t: &Track) -> PathBuf {
    crate::config::cache_file(Cache::Lyrics, (t.display_artist().to_lowercase(), t.display_title().to_lowercase()), "lrc")
}

/// Lyrics from a sidecar .lrc file or the file's tags, without going online.
pub fn local(t: &Track) -> Option<Lyrics> {
    // Sidecar .lrc (for CUE tracks try "<stem> - NN.lrc" too).
    let stem = t.path.with_extension("lrc");
    let mut candidates = vec![stem];
    if let (Some(n), Some(dir)) = (t.cue_index, t.path.parent()) {
        candidates.insert(0, dir.join(format!("{:02} - {}.lrc", n, t.display_title())));
    }
    // Media server tracks have no folder to hold a sidecar file.
    let sidecars = crate::vfs::kind(&t.path) != crate::vfs::Kind::Http;
    for c in candidates.into_iter().filter(|_| sidecars) {
        if let Ok(bytes) = crate::vfs::read(&c) {
            let mut l = parse_lrc(&crate::cue::decode_text(&bytes));
            l.source = SOURCE_SIDECAR.into();
            if !l.is_empty() {
                return Some(l);
            }
        }
    }
    if t.cue_index.is_none() && sidecars {
        use lofty::prelude::*;
        if let Ok(tagged) = crate::vfs::read_tags(&t.path) {
            for tag in tagged.tags() {
                if let Some(s) = tag.get_string(&ItemKey::Lyrics) {
                    let mut l = parse_lrc(s);
                    l.source = SOURCE_EMBEDDED.into();
                    if !l.is_empty() {
                        return Some(l);
                    }
                }
            }
        }
    }
    let c = cache_file(t);
    std::fs::read_to_string(c).ok().map(|s| {
        let mut l = parse_lrc(&s);
        l.source = SOURCE_LRCLIB_CACHED.into();
        l
    })
}

/// LRCLIB's record for a track: an exact match on artist, title, album and
/// length, or, if there's none, the best match on artist and title.
fn lrclib_record(t: &Track) -> Result<serde_json::Value> {
    let agent = crate::net::web();
    let artist = t.display_artist();
    let title = t.display_title();
    let secs = (t.duration_ms / MS_PER_SEC).to_string();
    let exact = agent
        .get(LRCLIB_GET_URL)
        .query("artist_name", artist)
        .query("track_name", &title)
        .query("album_name", &t.album)
        .query("duration", &secs)
        .call();
    match exact {
        Ok(r) => Ok(r.into_json()?),
        // Not found exactly: try the looser search. Other errors (offline,
        // server trouble) are reported as they are.
        Err(ureq::Error::Status(HTTP_NOT_FOUND, _)) => {
            let list: serde_json::Value =
                agent.get(LRCLIB_SEARCH_URL).query("artist_name", artist).query("track_name", &title).call()?.into_json()?;
            list.as_array().and_then(|a| a.first().cloned()).ok_or_else(|| anyhow!("no lyrics found"))
        }
        Err(e) => Err(e.into()),
    }
}

/// Synced lyrics if LRCLIB has them, otherwise plain.
fn lyrics_text(record: &serde_json::Value) -> Option<&str> {
    record["syncedLyrics"].as_str().filter(|s| !s.is_empty()).or_else(|| record["plainLyrics"].as_str()).filter(|s| !s.is_empty())
}

/// Query LRCLIB and cache the result.
pub fn fetch(t: &Track) -> Result<Lyrics> {
    let record = lrclib_record(t)?;
    let text = lyrics_text(&record).ok_or_else(|| anyhow!("no lyrics found"))?;
    let c = cache_file(t);
    // Not being able to cache isn't a reason to withhold the lyrics.
    if let Err(e) = std::fs::write(&c, text).with_context(|| format!("caching lyrics in {}", c.display())) {
        log::warn!("{e:#}");
    }
    let mut l = parse_lrc(text);
    l.source = SOURCE_LRCLIB.into();
    Ok(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_parsing() {
        let l = parse_lrc("[ar:X]\n[00:01.50]One\n[00:03.00][00:10.000]Two\n[offset:500]\n");
        assert_eq!(l.synced, vec![(1500, "One".into()), (3000, "Two".into()), (10000, "Two".into())]);
        assert_eq!(l.current_line(2000), Some(0));
        assert_eq!(l.current_line(500), None);
    }

    #[test]
    fn prefers_synced_lyrics() {
        let v = serde_json::json!({"syncedLyrics": "[00:01.00]a", "plainLyrics": "a"});
        assert_eq!(lyrics_text(&v), Some("[00:01.00]a"));
        let v = serde_json::json!({"syncedLyrics": "", "plainLyrics": "a"});
        assert_eq!(lyrics_text(&v), Some("a"));
        assert_eq!(lyrics_text(&serde_json::json!({})), None);
    }

    #[test]
    fn plain_lyrics() {
        let l = parse_lrc("Line a\nLine b");
        assert!(l.synced.is_empty());
        assert_eq!(l.lines().len(), 2);
    }
}
