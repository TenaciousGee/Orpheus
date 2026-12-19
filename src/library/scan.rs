// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Library scanner: walks library roots, reads tags with lofty, expands CUE
//! sheets (external, embedded `CUESHEET` tags and native FLAC cue blocks).

use super::Library;
use crate::util::extension_lower;

/// Report scan progress after this many files.
const PROGRESS_EVERY_FILES: usize = 25;
use crate::cue;
use crate::model::{Track, AUDIO_EXTENSIONS};
use crate::vfs;
use anyhow::Result;
use lofty::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub current: String,
}

fn mtime(p: &Path) -> i64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// CUE sheets are recognised by their extension.
const CUE_EXTENSION: &str = "cue";

/// Scan all roots. Unchanged files (same mtime) are skipped. Tracks that have
/// disappeared are hidden (`present = 0`) rather than deleted so that ratings
/// and play counts survive an unmounted drive.
///
/// Roots can be local folders or SMB shares (`smb://server/share/folder`). A
/// share that can't be reached hides its songs until it's back, just like an
/// unplugged drive.
pub fn scan(lib: &mut Library, roots: &[PathBuf], mut progress: impl FnMut(Progress)) -> Result<usize> {
    let listing = list_files(roots, &mut progress);
    let known = known_mtimes(lib)?;
    // Files seen this time. Anything known under these roots but not seen is
    // marked missing at the end (not up front, so the library never looks
    // empty while a background scan runs).
    let seen: HashSet<String> = listing.audio.iter().map(|(_, p)| p.to_string_lossy().into_owned()).collect();
    let mut counter = Counter { done: 0, total: listing.audio.len() + listing.cues.len() };

    // External CUE sheets first, so we know which audio files they cover.
    let (covered, from_cues) = scan_cue_sheets(lib, &listing, &seen, &mut counter, &mut progress)?;
    let from_files = scan_audio_files(lib, &listing, &covered, &known, &mut counter, &mut progress)?;
    mark_unseen_missing(lib, roots, &known, &seen)?;
    progress(Progress { done: counter.total, total: counter.total, current: String::new() });
    Ok(from_cues + from_files)
}

/// What a scan found on disc (or on the share).
struct Listing {
    /// (library root, file) for every audio file.
    audio: Vec<(PathBuf, PathBuf)>,
    /// (library root, file) for every CUE sheet.
    cues: Vec<(PathBuf, PathBuf)>,
    /// Modification times that came with the listing (SMB), saving a round
    /// trip per file.
    listed_mtime: HashMap<PathBuf, i64>,
}

impl Listing {
    fn mtime_of(&self, p: &Path) -> i64 {
        self.listed_mtime.get(p).copied().unwrap_or_else(|| mtime(p))
    }
}

/// Files processed so far, for progress reports.
struct Counter {
    done: usize,
    total: usize,
}

/// List every audio file and CUE sheet under the roots. A root that can't be
/// read is logged and skipped, so its songs are marked missing rather than
/// the whole scan failing.
fn list_files(roots: &[PathBuf], progress: &mut impl FnMut(Progress)) -> Listing {
    let mut listing = Listing { audio: Vec::new(), cues: Vec::new(), listed_mtime: HashMap::new() };
    for root in roots {
        let mut files: Vec<PathBuf> = Vec::new();
        if vfs::kind(root) == vfs::Kind::Smb {
            progress(Progress { done: 0, total: 0, current: format!("Reading {}", root.display()) });
            let mut v = Vec::new();
            if let Err(e) = vfs::walk_smb(root, &mut v) {
                log::warn!("{}: {e}", root.display());
            }
            for (p, mt) in v {
                listing.listed_mtime.insert(p.clone(), mt);
                files.push(p);
            }
        } else {
            for entry in WalkDir::new(root).follow_links(true) {
                match entry {
                    Ok(e) if e.file_type().is_file() => files.push(e.into_path()),
                    Ok(_) => {}
                    // An unreadable folder or a broken link: skip it, but say so.
                    Err(e) => log::warn!("scanning {}: {e}", root.display()),
                }
            }
        }
        for p in files {
            let ext = extension_lower(&p);
            if ext == CUE_EXTENSION {
                listing.cues.push((root.clone(), p));
            } else if AUDIO_EXTENSIONS.contains(&ext.as_str()) {
                listing.audio.push((root.clone(), p));
            }
        }
    }
    listing
}

/// The modification time recorded for each file in the library, used to
/// skip files that haven't changed.
fn known_mtimes(lib: &Library) -> Result<HashMap<String, i64>> {
    let mut st = lib.conn.prepare("SELECT path, MAX(mtime) FROM tracks GROUP BY path")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0))))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Add the tracks of every CUE sheet. Returns the audio files the sheets
/// cover (so they aren't also added as single tracks) and how many tracks
/// were added.
fn scan_cue_sheets(
    lib: &mut Library,
    listing: &Listing,
    seen: &HashSet<String>,
    counter: &mut Counter,
    progress: &mut impl FnMut(Progress),
) -> Result<(HashSet<PathBuf>, usize)> {
    let mut covered = HashSet::new();
    let mut added = 0;
    for (root, cue_path) in &listing.cues {
        counter.done += 1;
        progress(Progress { done: counter.done, total: counter.total, current: cue_path.display().to_string() });
        let bytes = match vfs::read(cue_path) {
            Ok(b) => b,
            Err(e) => {
                log::warn!("skipping {}: {e:#}", cue_path.display());
                continue;
            }
        };
        let sheet = cue::parse(&cue::decode_text(&bytes));
        let dir = cue_path.parent().unwrap_or(Path::new("/"));
        let mut file_cache: HashMap<PathBuf, Option<Track>> = HashMap::new();
        for rt in &cue::resolve(&sheet, dir, None) {
            let present =
                if vfs::is_remote(&rt.audio_path) { seen.contains(&*rt.audio_path.to_string_lossy()) } else { rt.audio_path.exists() };
            if !present {
                log::warn!("{}: referenced file missing: {}", cue_path.display(), rt.audio_path.display());
                continue;
            }
            covered.insert(rt.audio_path.clone());
            let base = file_cache
                .entry(rt.audio_path.clone())
                .or_insert_with(|| match read_file_at(&rt.audio_path, root, listing.mtime_of(&rt.audio_path)) {
                    Ok((t, _)) => Some(t),
                    Err(e) => {
                        log::warn!("skipping {}: {e:#}", rt.audio_path.display());
                        None
                    }
                })
                .clone();
            let Some(base) = base else { continue };
            lib.upsert(&cue_track(&base, &sheet, rt, Some(cue_path)))?;
            added += 1;
        }
    }
    Ok((covered, added))
}

/// Add or update every audio file not covered by a CUE sheet, skipping
/// unchanged ones. All in one transaction, which is much faster in SQLite.
fn scan_audio_files(
    lib: &mut Library,
    listing: &Listing,
    covered: &HashSet<PathBuf>,
    known: &HashMap<String, i64>,
    counter: &mut Counter,
    progress: &mut impl FnMut(Progress),
) -> Result<usize> {
    let mut added = 0;
    let tx = lib.conn.transaction()?;
    for (root, path) in &listing.audio {
        counter.done += 1;
        // Remote files are slow, so each one is reported; local ones in batches.
        if counter.done.is_multiple_of(PROGRESS_EVERY_FILES) || vfs::is_remote(path) {
            progress(Progress { done: counter.done, total: counter.total, current: path.display().to_string() });
        }
        if covered.contains(path) {
            continue;
        }
        let key = path.to_string_lossy().into_owned();
        let mt = listing.mtime_of(path);
        if known.get(&key) == Some(&mt) {
            tx.execute("UPDATE tracks SET present=1 WHERE path=?1", [&key])?;
            continue;
        }
        match read_file_at(path, root, mt) {
            Ok((base, sheet)) => {
                let embedded = embedded_cues(path, &base, sheet);
                if embedded.is_empty() {
                    super::upsert_conn(&tx, &base)?;
                    added += 1;
                } else {
                    for t in embedded {
                        super::upsert_conn(&tx, &t)?;
                        added += 1;
                    }
                }
            }
            Err(e) => log::warn!("skipping {}: {e:#}", path.display()),
        }
    }
    tx.commit()?;
    Ok(added)
}

/// Mark songs under the scanned roots that weren't found this time as missing.
fn mark_unseen_missing(lib: &mut Library, roots: &[PathBuf], known: &HashMap<String, i64>, seen: &HashSet<String>) -> Result<()> {
    let tx = lib.conn.transaction()?;
    for root in roots {
        let mut prefix = root.to_string_lossy().into_owned();
        if !prefix.ends_with('/') {
            prefix.push('/');
        }
        for path in known.keys().filter(|k| k.starts_with(&prefix) && !seen.contains(*k)) {
            tx.execute("UPDATE tracks SET present=0 WHERE path=?1 AND present=1", [path])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Read tags and stream properties for a single file.
pub fn read_file(path: &Path, root: &Path) -> Result<Track> {
    read_file_at(path, root, mtime(path)).map(|x| x.0)
}

/// Tags, stream properties and any embedded CUESHEET tag, from one read of
/// the file (which matters over a network).
fn read_file_at(path: &Path, root: &Path, mtime: i64) -> Result<(Track, Option<String>)> {
    let tagged = vfs::read_tags(path)?;
    let sheet = cuesheet_in(&tagged);
    let props = tagged.properties();
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let get = |k: ItemKey| tag.and_then(|t| t.get_string(&k)).map(|s| s.trim().to_string()).unwrap_or_default();
    let num = |s: String| s.split('/').next().and_then(|n| n.trim().parse::<u32>().ok());
    let year = {
        let y = get(ItemKey::Year);
        let y = if y.is_empty() { get(ItemKey::RecordingDate) } else { y };
        y.get(..4).and_then(|s| s.parse::<i32>().ok())
    };
    let ext = extension_lower(path);
    let codec = match ext.as_str() {
        "m4a" | "mp4" | "alac" => {
            if props.bit_depth().is_some() {
                "alac"
            } else {
                "aac"
            }
        }
        "wv" => "wavpack",
        "wav" | "wave" => "wav",
        "aif" | "aiff" | "aifc" => "aiff",
        "ogg" | "oga" => "vorbis",
        "mka" | "webm" => "matroska",
        e => e,
    }
    .to_string();
    let rg = |k: ItemKey| crate::audio::replaygain::parse_gain(&get(k));
    let t = Track {
        path: path.to_path_buf(),
        title: get(ItemKey::TrackTitle),
        artist: get(ItemKey::TrackArtist),
        album: get(ItemKey::AlbumTitle),
        album_artist: get(ItemKey::AlbumArtist),
        genre: get(ItemKey::Genre),
        mood: get(ItemKey::Mood),
        bpm: get(ItemKey::Bpm).parse().ok().or_else(|| get(ItemKey::IntegerBpm).parse().ok()),
        year,
        track_no: num(get(ItemKey::TrackNumber)),
        disc_no: num(get(ItemKey::DiscNumber)),
        duration_ms: props.duration().as_millis() as u64,
        sample_rate: props.sample_rate().unwrap_or(0),
        bits: props.bit_depth().map(|b| b as u32).filter(|_| !matches!(codec.as_str(), "mp3" | "aac" | "vorbis" | "opus")),
        channels: props.channels().unwrap_or(2) as u16,
        bitrate_kbps: props.audio_bitrate(),
        codec,
        rg_track_gain: rg(ItemKey::ReplayGainTrackGain),
        rg_track_peak: rg(ItemKey::ReplayGainTrackPeak),
        rg_album_gain: rg(ItemKey::ReplayGainAlbumGain),
        rg_album_peak: rg(ItemKey::ReplayGainAlbumPeak),
        mtime,
        root: root.to_string_lossy().into_owned(),
        ..Default::default()
    };
    Ok((t, sheet))
}

fn cue_track(base: &Track, sheet: &cue::CueSheet, rt: &cue::ResolvedCueTrack, cue_path: Option<&Path>) -> Track {
    let end = rt.end_ms.unwrap_or(base.duration_ms);
    Track {
        cue_path: Some(cue_path.map(|p| p.to_path_buf()).unwrap_or_else(|| base.path.clone())),
        cue_index: Some(rt.number.max(1)),
        start_ms: rt.start_ms,
        end_ms: rt.end_ms,
        title: rt.title.clone(),
        artist: rt.performer.clone().unwrap_or_else(|| base.artist.clone()),
        album: sheet.title.clone().unwrap_or_else(|| base.album.clone()),
        album_artist: sheet.performer.clone().unwrap_or_else(|| base.album_artist.clone()),
        genre: sheet.genre.clone().unwrap_or_else(|| base.genre.clone()),
        year: sheet.date.as_ref().and_then(|d| d.get(..4)?.parse().ok()).or(base.year),
        track_no: Some(rt.number),
        disc_no: sheet.disc_number.or(base.disc_no),
        duration_ms: end.saturating_sub(rt.start_ms),
        rg_album_gain: sheet.rg_album_gain.or(base.rg_album_gain),
        rg_album_peak: sheet.rg_album_peak.or(base.rg_album_peak),
        rg_track_gain: None,
        rg_track_peak: None,
        ..base.clone()
    }
}

/// Embedded cue sheets: a `CUESHEET` text tag (Vorbis comment / APEv2), or a
/// native FLAC CUESHEET metadata block exposed by Symphonia.
fn embedded_cues(path: &Path, base: &Track, sheet_tag: Option<String>) -> Vec<Track> {
    if let Some(text) = sheet_tag {
        let sheet = cue::parse(&text);
        let resolved = cue::resolve(&sheet, path.parent().unwrap_or(Path::new("/")), Some(path));
        if resolved.len() > 1 {
            return resolved.iter().map(|rt| cue_track(base, &sheet, rt, None)).collect();
        }
    }
    // (Native FLAC cue blocks need a second pass over the file: local only.)
    if extension_lower(path) == "flac" && !vfs::is_remote(path) {
        if let Ok((format, _)) = crate::audio::decoder::open_format(path) {
            let rate = base.sample_rate.max(1) as u64;
            let mut points: Vec<(u32, u64)> = format.cues().iter().map(|c| (c.index, c.start_ts)).collect();
            points.sort_by_key(|p| p.1);
            let lead_out = points.iter().find(|p| p.0 >= 100).map(|p| p.1);
            let tracks: Vec<_> = points.iter().filter(|p| p.0 < 100).collect();
            if tracks.len() > 1 {
                let sheet = cue::CueSheet::default();
                return tracks
                    .iter()
                    .enumerate()
                    .map(|(i, &&(n, ts))| {
                        let end = tracks.get(i + 1).map(|p| p.1).or(lead_out);
                        let rt = cue::ResolvedCueTrack {
                            audio_path: path.to_path_buf(),
                            number: n,
                            title: format!("{} {:02}", if base.album.is_empty() { "Track" } else { &base.album }, n),
                            performer: None,
                            start_ms: ts * 1000 / rate,
                            end_ms: end.map(|e| e * 1000 / rate),
                        };
                        cue_track(base, &sheet, &rt, None)
                    })
                    .collect();
            }
        }
    }
    Vec::new()
}

fn cuesheet_in(tagged: &lofty::file::TaggedFile) -> Option<String> {
    for tag in tagged.tags() {
        for item in tag.items() {
            if let ItemKey::Unknown(k) = item.key() {
                if k.eq_ignore_ascii_case("cuesheet") {
                    if let Some(t) = item.value().text() {
                        return Some(t.to_string());
                    }
                }
            }
        }
    }
    None
}

/// Add a single file (e.g. from an imported playlist) outside the normal roots.
pub fn add_single(lib: &Library, path: &Path) -> Result<Vec<i64>> {
    let (base, sheet) = read_file_at(path, path.parent().unwrap_or(Path::new("/")), mtime(path))?;
    let emb = embedded_cues(path, &base, sheet);
    if emb.is_empty() {
        Ok(vec![lib.upsert(&base)?])
    } else {
        emb.iter().map(|t| lib.upsert(t)).collect()
    }
}
