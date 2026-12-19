// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! M3U / M3U8 import and export.
//!
//! `.m3u8` is always UTF-8. Plain `.m3u` is written as UTF-8 as well (the
//! norm on Linux) and read as UTF-8 with a Latin-1 fallback. CUE tracks are
//! written as the audio file preceded by `#EXTORPHEUS-CUE:<n>` so Orpheus can
//! round-trip them, while other players will still find the file.

use crate::model::Track;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub cue_index: Option<u32>,
    pub title: Option<String>,
    pub duration_s: Option<i64>,
}

/// Extensions of the playlist files Orpheus can import.
pub const PLAYLIST_EXTENSIONS: &[&str] = &["m3u", "m3u8"];

/// Does the file's extension say it's an M3U playlist?
pub fn is_playlist_file(p: &std::path::Path) -> bool {
    PLAYLIST_EXTENSIONS.contains(&crate::util::extension_lower(p).as_str())
}

/// Write an extended M3U playlist, with paths relative to it if asked.
pub fn export(tracks: &[Track], dest: &Path, relative: bool) -> std::io::Result<()> {
    let base = dest.parent().unwrap_or(Path::new("/"));
    let mut s = String::from("#EXTM3U\n");
    for t in tracks {
        s.push_str(&format!("#EXTINF:{},{} - {}\n", t.duration_ms / 1000, t.display_artist(), t.display_title()));
        if let Some(n) = t.cue_index {
            s.push_str(&format!("#EXTORPHEUS-CUE:{n}\n"));
        }
        let p = if relative { relative_path(&t.path, base) } else { t.path.clone() };
        s.push_str(&p.to_string_lossy());
        s.push('\n');
    }
    std::fs::write(dest, s)
}

/// Read an M3U or M3U8 playlist file.
pub fn import(src: &Path) -> std::io::Result<Vec<Entry>> {
    let bytes = std::fs::read(src)?;
    let text = crate::cue::decode_text(&bytes);
    let base = src.parent().unwrap_or(Path::new("/"));
    Ok(parse(&text, base))
}

/// Parse M3U text; relative paths are taken from `base`.
pub fn parse(text: &str, base: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut title = None;
    let mut dur = None;
    let mut cue = None;
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        if let Some(rest) = l.strip_prefix("#EXTINF:") {
            let (d, t) = rest.split_once(',').unwrap_or((rest, ""));
            dur = d.split_whitespace().next().and_then(|v| v.parse().ok());
            title = Some(t.trim().to_string()).filter(|s| !s.is_empty());
            continue;
        }
        if let Some(n) = l.strip_prefix("#EXTORPHEUS-CUE:") {
            cue = n.trim().parse().ok();
            continue;
        }
        if l.starts_with('#') {
            continue;
        }
        let path = if let Some(u) = l.strip_prefix("file://") {
            PathBuf::from(percent_encoding::percent_decode_str(u).decode_utf8_lossy().into_owned())
        } else {
            let p = PathBuf::from(l.replace('\\', "/"));
            if p.is_absolute() {
                p
            } else {
                base.join(p)
            }
        };
        out.push(Entry { path, cue_index: cue.take(), title: title.take(), duration_s: dur.take() });
    }
    out
}

fn relative_path(target: &Path, base: &Path) -> PathBuf {
    let t: Vec<_> = target.components().collect();
    let b: Vec<_> = base.components().collect();
    let common = t.iter().zip(b.iter()).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return target.to_path_buf();
    }
    let mut p = PathBuf::new();
    for _ in common..b.len() {
        p.push("..");
    }
    for c in &t[common..] {
        p.push(c);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_extended_and_relative() {
        let t = "#EXTM3U\n#EXTINF:123,Artist - Song\n../Music/a.flac\n#EXTORPHEUS-CUE:3\n/abs/b.flac\nfile:///x/y%20z.mp3\n";
        let e = parse(t, Path::new("/home/u/Playlists"));
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].path, PathBuf::from("/home/u/Playlists/../Music/a.flac"));
        assert_eq!(e[0].duration_s, Some(123));
        assert_eq!(e[1].cue_index, Some(3));
        assert_eq!(e[2].path, PathBuf::from("/x/y z.mp3"));
    }

    #[test]
    fn relative_paths() {
        assert_eq!(relative_path(Path::new("/m/a/b.flac"), Path::new("/m/p")), PathBuf::from("../a/b.flac"));
    }

    #[test]
    fn roundtrip() {
        let dir = std::env::temp_dir().join(format!("orpheus-m3u-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("x.m3u8");
        let tr = vec![Track {
            path: "/m/a.flac".into(),
            title: "Ä".into(),
            artist: "B".into(),
            duration_ms: 61_000,
            cue_index: Some(2),
            ..Default::default()
        }];
        export(&tr, &dest, false).unwrap();
        let e = import(&dest).unwrap();
        assert_eq!(e[0].path, PathBuf::from("/m/a.flac"));
        assert_eq!(e[0].cue_index, Some(2));
        assert_eq!(e[0].title.as_deref(), Some("B - Ä"));
    }
}
