// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Album artwork: embedded pictures, folder images, cached downloads, and
//! online lookup (MusicBrainz + Cover Art Archive, then iTunes Search).

use crate::model::Track;
use anyhow::{anyhow, Result};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};

const UA: &str = concat!("Orpheus/", env!("CARGO_PKG_VERSION"), " ( https://github.com/orpheus-player/orpheus )");
const FOLDER_NAMES: &[&str] = &["cover", "folder", "front", "album", "albumart", "artwork"];

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(12)).user_agent(UA).build()
}

fn cache_file(artist: &str, album: &str) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    artist.to_lowercase().hash(&mut h);
    album.to_lowercase().hash(&mut h);
    crate::config::cache_dir().join("art").join(format!("{:016x}.jpg", h.finish()))
}

/// Find artwork without touching the network.
pub fn local(t: &Track) -> Option<Vec<u8>> {
    // Media server covers are fetched into the cache when the library syncs.
    if crate::vfs::kind(&t.path) == crate::vfs::Kind::Http {
        return std::fs::read(cache_file(t.group_artist(), &t.album)).ok();
    }
    embedded(&t.path).or_else(|| folder_image(t.path.parent()?)).or_else(|| std::fs::read(cache_file(t.group_artist(), &t.album)).ok())
}

/// Store a media server's cover for an album (if none is cached yet).
pub fn cache_remote(artist: &str, album: &str, url: &str) {
    let f = cache_file(artist, album);
    if f.exists() {
        return;
    }
    match crate::vfs::http::get_bytes(url, 20 * 1024 * 1024) {
        Ok(b) if b.len() > 256 && image::guess_format(&b).is_ok() => {
            let _ = std::fs::create_dir_all(f.parent().unwrap());
            let _ = std::fs::write(&f, b);
        }
        Ok(_) => {}
        Err(e) => log::debug!("cover {url}: {e}"),
    }
}

pub fn embedded(path: &Path) -> Option<Vec<u8>> {
    use lofty::picture::PictureType;
    use lofty::prelude::*;
    let tagged = crate::vfs::read_tags(path).ok()?;
    let mut best: Option<Vec<u8>> = None;
    for tag in tagged.tags() {
        for p in tag.pictures() {
            if p.pic_type() == PictureType::CoverFront {
                return Some(p.data().to_vec());
            }
            if best.is_none() {
                best = Some(p.data().to_vec());
            }
        }
    }
    best
}

pub fn folder_image(dir: &Path) -> Option<Vec<u8>> {
    let mut candidates: Vec<(usize, PathBuf)> = Vec::new();
    for e in crate::vfs::list_dir(dir).ok()? {
        let p = e.path;
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if !matches!(ext.as_str(), "jpg" | "jpeg" | "png") {
            continue;
        }
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        let rank = FOLDER_NAMES.iter().position(|n| stem == *n || stem.starts_with(n)).unwrap_or(FOLDER_NAMES.len());
        candidates.push((rank, p));
    }
    candidates.sort();
    candidates.first().and_then(|(_, p)| crate::vfs::read(p).ok())
}

fn get_bytes(url: &str) -> Result<Vec<u8>> {
    let resp = agent().get(url).call()?;
    let mut v = Vec::new();
    resp.into_reader().take(20 * 1024 * 1024).read_to_end(&mut v)?;
    if v.len() < 1024 {
        return Err(anyhow!("image too small"));
    }
    Ok(v)
}

fn musicbrainz(artist: &str, album: &str) -> Result<Vec<u8>> {
    let q = format!("release:\"{}\" AND artist:\"{}\"", album.replace('"', ""), artist.replace('"', ""));
    let v: serde_json::Value = agent()
        .get("https://musicbrainz.org/ws/2/release/")
        .query("query", &q)
        .query("fmt", "json")
        .query("limit", "5")
        .call()?
        .into_json()?;
    let releases = v["releases"].as_array().ok_or_else(|| anyhow!("no releases"))?;
    for r in releases {
        if r["score"].as_i64().unwrap_or(0) < 80 {
            continue;
        }
        if let Some(id) = r["id"].as_str() {
            if let Ok(img) = get_bytes(&format!("https://coverartarchive.org/release/{id}/front-500")) {
                return Ok(img);
            }
        }
    }
    Err(anyhow!("no cover art on MusicBrainz"))
}

fn itunes(artist: &str, album: &str) -> Result<Vec<u8>> {
    let v: serde_json::Value = agent()
        .get("https://itunes.apple.com/search")
        .query("term", &format!("{artist} {album}"))
        .query("entity", "album")
        .query("limit", "5")
        .call()?
        .into_json()?;
    let a = album.to_lowercase();
    for r in v["results"].as_array().ok_or_else(|| anyhow!("no results"))? {
        let name = r["collectionName"].as_str().unwrap_or("").to_lowercase();
        if !(name.contains(&a) || a.contains(&name)) {
            continue;
        }
        if let Some(u) = r["artworkUrl100"].as_str() {
            return get_bytes(&u.replace("100x100bb", "1000x1000bb"));
        }
    }
    Err(anyhow!("no artwork on iTunes"))
}

/// Download artwork for a track's album and store it (album folder or cache).
pub fn download(t: &Track, save_to_folder: bool) -> Result<Vec<u8>> {
    let artist = t.group_artist().to_string();
    if t.album.is_empty() {
        return Err(anyhow!("track has no album tag"));
    }
    let img = musicbrainz(&artist, &t.album).or_else(|e| {
        log::info!("MusicBrainz: {e:#}; trying iTunes");
        itunes(&artist, &t.album)
    })?;
    let dest = match t.path.parent() {
        Some(d) if save_to_folder && !d.join("cover.jpg").exists() => d.join("cover.jpg"),
        _ => cache_file(&artist, &t.album),
    };
    if let Some(p) = dest.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    std::fs::write(&dest, &img)?;
    Ok(img)
}

/// Decode image bytes to RGBA, downscaled to at most `max` pixels square.
pub fn decode_rgba(bytes: &[u8], max: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > max || img.height() > max { img.thumbnail(max, max) } else { img };
    let rgba = img.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}
