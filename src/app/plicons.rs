// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Playlist icons: a mosaic of the covers of the albums a playlist draws on most.
//!
//! One album fills the icon; two to four albums share it as vertical slices,
//! each slice taken from the middle of its cover, most-used album first.

use super::tree::PlNode;
use super::*;
use crate::online::artwork;
use std::collections::HashMap;

/// Icon size in pixels (shown at 44 logical pixels, so sharp on HiDPI screens too).
pub const SIZE: u32 = 96;
const MAX_SLICES: usize = 4;
/// Covers are decoded at most this size before being cropped and scaled.
const COVER_DECODE_PX: u32 = 400;
const BACKGROUND: image::Rgba<u8> = image::Rgba([30, 30, 34, 255]);
/// The thin seam drawn between slices: black, mostly opaque.
const SEAM: image::Rgba<u8> = image::Rgba([0, 0, 0, 200]);
/// Placeholder gradient: two colours (hue offset, saturation, lightness)
/// derived from the album name, so each album keeps its own colours.
const PLACEHOLDER_HUE_SHIFT_DEG: f32 = 40.0;
const PLACEHOLDER_LIGHT: (f32, f32) = (0.45, 0.42);
const PLACEHOLDER_DARK: (f32, f32) = (0.5, 0.22);
const DEGREES_PER_TURN: f32 = 360.0;
/// HSL hue sectors are 60 degrees wide.
const DEGREES_PER_HUE_SECTOR: f32 = 60.0;

/// The albums to show for a list of tracks: one representative track per
/// album, most tracks first (ties go to the album that appears first).
pub fn pick_albums(tracks: &[Track]) -> Vec<Track> {
    let mut counts: HashMap<String, (usize, usize, &Track)> = HashMap::new();
    for (i, t) in tracks.iter().enumerate() {
        let key = album_key(t);
        counts.entry(key).and_modify(|e| e.0 += 1).or_insert((1, i, t));
    }
    let mut v: Vec<_> = counts.into_values().collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    v.into_iter().take(MAX_SLICES).map(|(_, _, t)| t.clone()).collect()
}

fn album_key(t: &Track) -> String {
    let artist = if t.album_artist.is_empty() { t.display_artist() } else { &t.album_artist };
    let album = if t.album.is_empty() { t.path.parent().map(|p| p.display().to_string()).unwrap_or_default() } else { t.album.clone() };
    format!("{}\u{1}{}", artist.to_lowercase(), album.to_lowercase())
}

/// A cheap key that changes when the icon would.
pub fn signature(albums: &[Track]) -> String {
    albums.iter().map(album_key).collect::<Vec<_>>().join("\u{2}")
}

/// Build the mosaic as RGBA.
pub fn render(albums: &[Track]) -> Vec<u8> {
    let s = SIZE;
    let mut out = image::RgbaImage::from_pixel(s, s, BACKGROUND);
    let n = albums.len().max(1) as u32;
    for (i, t) in albums.iter().enumerate() {
        let x0 = i as u32 * s / n;
        let x1 = (i as u32 + 1) * s / n;
        let cover = artwork::local(t)
            .and_then(|b| artwork::decode_rgba(&b, COVER_DECODE_PX))
            .and_then(|(w, h, px)| image::RgbaImage::from_raw(w, h, px))
            .map(|img| square(&img, s));
        let slice_w = x1 - x0;
        // Take the middle of the cover for this slice.
        let off = (s - slice_w) / 2;
        for y in 0..s {
            for x in 0..slice_w {
                let px = match &cover {
                    Some(c) => *c.get_pixel(off + x, y),
                    None => placeholder(t, x + off, y, s),
                };
                out.put_pixel(x0 + x, y, px);
            }
        }
        // A thin dark seam between slices.
        if i > 0 {
            for y in 0..s {
                out.put_pixel(x0, y, SEAM);
            }
        }
    }
    out.into_raw()
}

/// Centre-crop to a square and scale to `s`.
fn square(img: &image::RgbaImage, s: u32) -> image::RgbaImage {
    let (w, h) = img.dimensions();
    let m = w.min(h);
    let cropped = image::imageops::crop_imm(img, (w - m) / 2, (h - m) / 2, m, m).to_image();
    image::imageops::resize(&cropped, s, s, image::imageops::FilterType::Triangle)
}

/// A soft two-tone gradient, coloured from the album name, for albums without art.
fn placeholder(t: &Track, x: u32, y: u32, s: u32) -> image::Rgba<u8> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    album_key(t).hash(&mut h);
    let v = h.finish();
    let hue = (v % DEGREES_PER_TURN as u64) as f32;
    let (r1, g1, b1) = hsl(hue, PLACEHOLDER_LIGHT.0, PLACEHOLDER_LIGHT.1);
    let (r2, g2, b2) = hsl((hue + PLACEHOLDER_HUE_SHIFT_DEG) % DEGREES_PER_TURN, PLACEHOLDER_DARK.0, PLACEHOLDER_DARK.1);
    let k = (x + y) as f32 / (2 * s) as f32;
    let mix = |a: f32, b: f32| ((a + (b - a) * k) * 255.0) as u8;
    image::Rgba([mix(r1, r2), mix(g1, g2), mix(b1, b2), 255])
}

/// HSL to RGB (all 0..1 except the hue in degrees), the standard formula:
/// https://en.wikipedia.org/wiki/HSL_and_HSV#HSL_to_RGB
fn hsl(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h / DEGREES_PER_HUE_SECTOR;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    (r + m, g + m, b + m)
}

impl App {
    /// Make sure every playlist row has its mosaic, building missing ones in the background.
    pub(super) fn ensure_playlist_icons(&mut self, wanted: Vec<(i64, Vec<Track>)>) {
        for (id, tracks) in wanted {
            let albums = pick_albums(&tracks);
            let sig = signature(&albums);
            if self.pl_icons.get(&id).map(|(s, _)| s == &sig).unwrap_or(false) || self.pl_icons_pending.get(&id) == Some(&sig) {
                continue;
            }
            self.pl_icons_pending.insert(id, sig.clone());
            let tx = self.bg_tx.clone();
            std::thread::spawn(move || {
                let px = render(&albums);
                crate::util::send_or_drop(&tx, Bg::PlaylistIcon(id, sig, px));
            });
        }
    }

    pub(super) fn on_playlist_icon(&mut self, id: i64, sig: String, px: Vec<u8>) {
        if self.pl_icons_pending.get(&id) == Some(&sig) {
            self.pl_icons_pending.remove(&id);
        }
        let img = rgba_image(SIZE, SIZE, &px);
        self.pl_icons.insert(id, (sig, img.clone()));
        for (i, n) in self.pl_nodes.iter().enumerate() {
            if matches!(n, PlNode::Playlist(pid, _) if *pid == id) {
                if let Some(mut r) = self.pl_model.row_data(i) {
                    r.icon = img.clone();
                    r.has_icon = true;
                    self.pl_model.set_row_data(i, r);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(album: &str, n: i64) -> Track {
        Track { id: n, album: album.into(), album_artist: "A".into(), path: format!("/m/{album}/{n}.flac").into(), ..Default::default() }
    }

    #[test]
    fn biggest_albums_first_up_to_four() {
        let tracks = vec![t("x", 1), t("y", 2), t("y", 3), t("z", 4), t("w", 5), t("v", 6), t("y", 7), t("z", 8)];
        let picked: Vec<String> = pick_albums(&tracks).iter().map(|t| t.album.clone()).collect();
        assert_eq!(picked, ["y", "z", "x", "w"]);
        assert_eq!(render(&pick_albums(&tracks)).len(), (SIZE * SIZE * 4) as usize);
    }
}
