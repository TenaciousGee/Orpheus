// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Lyrics: sidecar `.lrc` files, embedded tags, cache, and LRCLIB lookup.

use crate::model::Track;
use anyhow::{anyhow, Result};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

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
    let frac_ms = match frac.len() {
        1 => frac.parse::<u64>().ok()? * 100,
        2 => frac.parse::<u64>().ok()? * 10,
        _ => frac.get(..3)?.parse::<u64>().ok()?,
    };
    Some(m * 60_000 + sec * 1000 + frac_ms)
}

fn cache_file(t: &Track) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.display_artist().to_lowercase().hash(&mut h);
    t.display_title().to_lowercase().hash(&mut h);
    crate::config::cache_dir().join("lyrics").join(format!("{:016x}.lrc", h.finish()))
}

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
            l.source = "Local .lrc".into();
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
                    l.source = "Embedded".into();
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
        l.source = "LRCLIB (cached)".into();
        l
    })
}

/// Query LRCLIB and cache the result.
pub fn fetch(t: &Track) -> Result<Lyrics> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent(concat!("Orpheus/", env!("CARGO_PKG_VERSION")))
        .build();
    let artist = t.display_artist();
    let title = t.display_title();
    let dur = (t.duration_ms / 1000).to_string();
    let exact = agent
        .get("https://lrclib.net/api/get")
        .query("artist_name", artist)
        .query("track_name", &title)
        .query("album_name", &t.album)
        .query("duration", &dur)
        .call();
    let v: serde_json::Value = match exact {
        Ok(r) => r.into_json()?,
        Err(_) => {
            let list: serde_json::Value =
                agent.get("https://lrclib.net/api/search").query("artist_name", artist).query("track_name", &title).call()?.into_json()?;
            list.as_array().and_then(|a| a.first().cloned()).ok_or_else(|| anyhow!("no lyrics found"))?
        }
    };
    let text = v["syncedLyrics"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| v["plainLyrics"].as_str())
        .ok_or_else(|| anyhow!("no lyrics found"))?;
    let c = cache_file(t);
    let _ = std::fs::create_dir_all(c.parent().unwrap());
    let _ = std::fs::write(&c, text);
    let mut l = parse_lrc(text);
    l.source = "LRCLIB".into();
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
    fn plain_lyrics() {
        let l = parse_lrc("Line a\nLine b");
        assert!(l.synced.is_empty());
        assert_eq!(l.lines().len(), 2);
    }
}
