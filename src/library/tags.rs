// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Writing tags back to music files.

use anyhow::{bail, Result};
use lofty::config::WriteOptions;
use lofty::picture::{Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::{ItemKey, Tag};
use std::path::Path;

/// The editable fields, in the order shown: (key, label).
pub const FIELDS: &[(&str, &str)] = &[
    ("title", "Title"),
    ("artist", "Artist"),
    ("album", "Album"),
    ("album_artist", "Album artist"),
    ("genre", "Genre"),
    ("mood", "Mood"),
    ("year", "Year"),
    ("track", "Track"),
    ("disc", "Disc"),
    ("bpm", "BPM"),
    ("composer", "Composer"),
    ("comment", "Comment"),
];

fn item_key(field: &str) -> Option<ItemKey> {
    Some(match field {
        "title" => ItemKey::TrackTitle,
        "artist" => ItemKey::TrackArtist,
        "album" => ItemKey::AlbumTitle,
        "album_artist" => ItemKey::AlbumArtist,
        "genre" => ItemKey::Genre,
        "mood" => ItemKey::Mood,
        "year" => ItemKey::Year,
        "track" => ItemKey::TrackNumber,
        "disc" => ItemKey::DiscNumber,
        "bpm" => ItemKey::Bpm,
        "composer" => ItemKey::Composer,
        "comment" => ItemKey::Comment,
        _ => return None,
    })
}

/// Read one field from a file's tags (for the editor).
pub fn read_field(tag: Option<&Tag>, field: &str) -> String {
    let Some(tag) = tag else { return String::new() };
    match field {
        "year" => tag.year().map(|y| y.to_string()).or_else(|| tag.get_string(&ItemKey::Year).map(|s| s.to_string())).unwrap_or_default(),
        "track" => tag.track().map(|n| n.to_string()).unwrap_or_default(),
        "disc" => tag.disk().map(|n| n.to_string()).unwrap_or_default(),
        f => item_key(f).and_then(|k| tag.get_string(&k).map(|s| s.trim().to_string())).unwrap_or_default(),
    }
}

/// Current values of every field for a file.
pub fn read_all(path: &Path) -> Result<Vec<String>> {
    let tagged = lofty::read_from_path(path)?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    Ok(FIELDS.iter().map(|(k, _)| read_field(tag, k)).collect())
}

/// What to do with the cover art.
pub enum Cover {
    Keep,
    Remove,
    Set(Vec<u8>),
}

/// Change the given fields (an empty value removes the field) and save.
pub fn write(path: &Path, changes: &[(String, String)], cover: &Cover) -> Result<()> {
    let mut tagged = lofty::read_from_path(path)?;
    if tagged.primary_tag_mut().is_none() {
        let tt = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(tt));
    }
    let Some(tag) = tagged.primary_tag_mut() else { bail!("this file can't hold tags") };
    for (field, value) in changes {
        let value = value.trim();
        match field.as_str() {
            "track" | "disc" => {
                let n = value.split('/').next().unwrap_or("").trim();
                if n.is_empty() {
                    if field == "track" {
                        tag.remove_track();
                    } else {
                        tag.remove_disk();
                    }
                } else {
                    let Ok(n) = n.parse::<u32>() else { bail!("{} must be a number", if field == "track" { "Track" } else { "Disc" }) };
                    if field == "track" {
                        tag.set_track(n);
                    } else {
                        tag.set_disk(n);
                    }
                }
            }
            "year" => {
                if value.is_empty() {
                    tag.remove_year();
                } else if let Ok(y) = value.get(..4).unwrap_or(value).parse::<u32>() {
                    tag.set_year(y);
                } else {
                    bail!("Year must be a number");
                }
            }
            f => {
                let Some(k) = item_key(f) else { continue };
                if value.is_empty() {
                    tag.remove_key(&k);
                } else {
                    tag.insert_text(k, value.to_string());
                }
            }
        }
    }
    match cover {
        Cover::Keep => {}
        Cover::Remove => tag.remove_picture_type(PictureType::CoverFront),
        Cover::Set(bytes) => {
            let mut pic = Picture::from_reader(&mut std::io::Cursor::new(bytes))?;
            pic.set_pic_type(PictureType::CoverFront);
            tag.remove_picture_type(PictureType::CoverFront);
            tag.push_picture(pic);
        }
    }
    tag.save_to_path(path, WriteOptions::default())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_back_a_flac() {
        // A tiny valid FLAC made with the encoder in the test helpers.
        let dir = std::env::temp_dir().join(format!("orpheus-tags-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.flac");
        let ok = std::process::Command::new("ffmpeg")
            .args(["-v", "quiet", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=1", "-ac", "2"])
            .arg(&p)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            return; // no ffmpeg here
        }
        let changes = vec![
            ("title".to_string(), "Test Title".to_string()),
            ("artist".to_string(), "Someone".to_string()),
            ("track".to_string(), "3/10".to_string()),
            ("year".to_string(), "1999".to_string()),
        ];
        write(&p, &changes, &Cover::Keep).unwrap();
        let v = read_all(&p).unwrap();
        assert_eq!(v[0], "Test Title");
        assert_eq!(v[1], "Someone");
        assert_eq!(v[6], "1999");
        assert_eq!(v[7], "3");
        // Clearing removes the field.
        write(&p, &[("artist".to_string(), String::new())], &Cover::Keep).unwrap();
        assert_eq!(read_all(&p).unwrap()[1], "");
        assert!(write(&p, &[("track".to_string(), "x".to_string())], &Cover::Keep).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
