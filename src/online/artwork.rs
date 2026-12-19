// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Album artwork: embedded pictures, folder images, cached downloads, and
//! online lookup (MusicBrainz + Cover Art Archive, then iTunes Search).
//!
//! Looking locally never touches the network; downloading is only done when
//! the matching option in Settings > Online is on.

use crate::config::Cache;
use crate::model::Track;
use crate::util::extension_lower;
use anyhow::{anyhow, Context, Result};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Folder image names, best first ("cover.jpg" beats "folder.png").
const FOLDER_NAMES: &[&str] = &["cover", "folder", "front", "album", "albumart", "artwork"];
const FOLDER_IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png"];
/// What a downloaded cover is saved as in the album's folder.
const SAVED_COVER_NAME: &str = "cover.jpg";

/// Covers bigger than this are refused (a sane limit for one picture).
const MAX_COVER_BYTES: u64 = 20 * 1024 * 1024;
/// Smaller answers are error pages or placeholders, not pictures.
const MIN_DOWNLOAD_BYTES: usize = 1024;
const MIN_SERVER_COVER_BYTES: usize = 256;

const MUSICBRAINZ_SEARCH_URL: &str = "https://musicbrainz.org/ws/2/release/";
const COVER_ART_ARCHIVE_URL: &str = "https://coverartarchive.org/release";
/// The 500 px front cover: plenty for the Now Playing pane.
const COVER_ART_ARCHIVE_SIZE: &str = "front-500";
const ITUNES_SEARCH_URL: &str = "https://itunes.apple.com/search";
/// iTunes gives 100 px thumbnail URLs; the same URL serves larger sizes.
const ITUNES_THUMB_SIZE: &str = "100x100bb";
const ITUNES_FULL_SIZE: &str = "1000x1000bb";
/// Candidates to consider from each search.
const SEARCH_LIMIT: &str = "5";
/// MusicBrainz scores its matches out of 100; below this they're often the
/// wrong album.
const MIN_MUSICBRAINZ_SCORE: i64 = 80;

fn cache_file(artist: &str, album: &str) -> PathBuf {
    crate::config::cache_file(Cache::Artwork, (artist.to_lowercase(), album.to_lowercase()), "jpg")
}

fn read_cached(artist: &str, album: &str) -> Option<Vec<u8>> {
    std::fs::read(cache_file(artist, album)).ok()
}

/// Find artwork without touching the network: embedded, then a folder
/// image, then the cache. Media server songs only have the cache (their
/// covers are fetched when the library syncs).
pub fn local(t: &Track) -> Option<Vec<u8>> {
    if crate::vfs::kind(&t.path) == crate::vfs::Kind::Http {
        return read_cached(t.group_artist(), &t.album);
    }
    embedded(&t.path).or_else(|| folder_image(t.path.parent()?)).or_else(|| read_cached(t.group_artist(), &t.album))
}

/// Store a media server's cover for an album, if none is cached yet.
pub fn cache_remote(artist: &str, album: &str, url: &str) -> Result<()> {
    let f = cache_file(artist, album);
    if f.exists() {
        return Ok(());
    }
    let bytes = crate::vfs::http::get_bytes(url, MAX_COVER_BYTES).with_context(|| format!("fetching cover {url}"))?;
    if bytes.len() < MIN_SERVER_COVER_BYTES || image::guess_format(&bytes).is_err() {
        return Err(anyhow!("{url} isn't a picture"));
    }
    std::fs::write(&f, bytes).with_context(|| format!("saving {}", f.display()))
}

/// The front cover embedded in a file's tags, or else its first picture.
pub fn embedded(path: &Path) -> Option<Vec<u8>> {
    use lofty::picture::PictureType;
    use lofty::prelude::*;
    let tagged = crate::vfs::read_tags(path).ok()?;
    let mut first: Option<Vec<u8>> = None;
    for tag in tagged.tags() {
        for p in tag.pictures() {
            if p.pic_type() == PictureType::CoverFront {
                return Some(p.data().to_vec());
            }
            first.get_or_insert_with(|| p.data().to_vec());
        }
    }
    first
}

/// Rank a picture file name: lower is better, `None` if it isn't a picture.
fn folder_image_rank(p: &Path) -> Option<usize> {
    if !FOLDER_IMAGE_EXTENSIONS.contains(&extension_lower(p).as_str()) {
        return None;
    }
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    Some(FOLDER_NAMES.iter().position(|n| stem == *n || stem.starts_with(n)).unwrap_or(FOLDER_NAMES.len()))
}

/// The best-named picture in a folder (local or on a share).
pub fn folder_image(dir: &Path) -> Option<Vec<u8>> {
    let best = crate::vfs::list_dir(dir).ok()?.into_iter().filter_map(|e| Some((folder_image_rank(&e.path)?, e.path))).min()?;
    crate::vfs::read(&best.1).ok()
}

fn download_image(url: &str) -> Result<Vec<u8>> {
    let resp = crate::net::web().get(url).call()?;
    let mut v = Vec::new();
    resp.into_reader().take(MAX_COVER_BYTES).read_to_end(&mut v)?;
    if v.len() < MIN_DOWNLOAD_BYTES {
        return Err(anyhow!("image too small"));
    }
    Ok(v)
}

fn musicbrainz(artist: &str, album: &str) -> Result<Vec<u8>> {
    let q = format!("release:\"{}\" AND artist:\"{}\"", album.replace('"', ""), artist.replace('"', ""));
    let v: serde_json::Value = crate::net::web()
        .get(MUSICBRAINZ_SEARCH_URL)
        .query("query", &q)
        .query("fmt", "json")
        .query("limit", SEARCH_LIMIT)
        .call()?
        .into_json()?;
    let releases = v["releases"].as_array().ok_or_else(|| anyhow!("no releases"))?;
    for r in releases.iter().filter(|r| r["score"].as_i64().is_some_and(|s| s >= MIN_MUSICBRAINZ_SCORE)) {
        let Some(id) = r["id"].as_str() else { continue };
        match download_image(&format!("{COVER_ART_ARCHIVE_URL}/{id}/{COVER_ART_ARCHIVE_SIZE}")) {
            Ok(img) => return Ok(img),
            Err(e) => log::debug!("Cover Art Archive {id}: {e:#}"),
        }
    }
    Err(anyhow!("no cover art on MusicBrainz"))
}

fn itunes(artist: &str, album: &str) -> Result<Vec<u8>> {
    let v: serde_json::Value = crate::net::web()
        .get(ITUNES_SEARCH_URL)
        .query("term", &format!("{artist} {album}"))
        .query("entity", "album")
        .query("limit", SEARCH_LIMIT)
        .call()?
        .into_json()?;
    let a = album.to_lowercase();
    for r in v["results"].as_array().ok_or_else(|| anyhow!("no results"))? {
        let name = r["collectionName"].as_str().unwrap_or("").to_lowercase();
        if !(name.contains(&a) || a.contains(&name)) {
            continue;
        }
        if let Some(u) = r["artworkUrl100"].as_str() {
            return download_image(&u.replace(ITUNES_THUMB_SIZE, ITUNES_FULL_SIZE));
        }
    }
    Err(anyhow!("no artwork on iTunes"))
}

/// Where a downloaded cover goes: beside the music if asked (and the album
/// is on this computer with no cover.jpg yet), otherwise the cache.
fn download_destination(t: &Track, save_to_folder: bool) -> PathBuf {
    match t.path.parent() {
        Some(d) if save_to_folder && !crate::vfs::is_remote(d) && !d.join(SAVED_COVER_NAME).exists() => d.join(SAVED_COVER_NAME),
        _ => cache_file(t.group_artist(), &t.album),
    }
}

/// Download artwork for a track's album and store it.
pub fn download(t: &Track, save_to_folder: bool) -> Result<Vec<u8>> {
    if t.album.is_empty() {
        return Err(anyhow!("track has no album tag"));
    }
    let artist = t.group_artist();
    let img = musicbrainz(artist, &t.album).or_else(|e| {
        log::info!("MusicBrainz: {e:#}; trying iTunes");
        itunes(artist, &t.album)
    })?;
    let dest = download_destination(t, save_to_folder);
    if let Some(p) = dest.parent() {
        crate::config::ensure_dir(p);
    }
    std::fs::write(&dest, &img).with_context(|| format!("saving {}", dest.display()))?;
    Ok(img)
}

/// Decode image bytes to RGBA, downscaled to at most `max_px` pixels square.
pub fn decode_rgba(bytes: &[u8], max_px: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > max_px || img.height() > max_px { img.thumbnail(max_px, max_px) } else { img };
    let rgba = img.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_images_rank_by_name() {
        assert_eq!(folder_image_rank(Path::new("/a/cover.jpg")), Some(0));
        assert_eq!(folder_image_rank(Path::new("/a/Folder.PNG")), Some(1));
        assert_eq!(folder_image_rank(Path::new("/a/scan01.jpg")), Some(FOLDER_NAMES.len()));
        assert_eq!(folder_image_rank(Path::new("/a/notes.txt")), None);
    }

    #[test]
    fn network_albums_save_covers_to_the_cache() {
        let t = Track { path: "smb://nas/music/A/01.flac".into(), album: "A".into(), artist: "B".into(), ..Default::default() };
        assert!(!download_destination(&t, true).to_string_lossy().starts_with("smb://"));
    }
}
