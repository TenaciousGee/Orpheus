// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! End-to-end checks against real files generated with FFmpeg.
//! Skipped automatically when `ffmpeg` is not installed.

use crate::audio::decoder::Decoder;
use crate::library::Library;
use std::path::{Path, PathBuf};
use std::process::Command;

fn ffmpeg(args: &[&str]) -> bool {
    Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-y"]).args(args).status().map(|s| s.success()).unwrap_or(false)
}

fn fixtures() -> Option<PathBuf> {
    if !crate::audio::decoder::ffmpeg_available() {
        eprintln!("ffmpeg not installed; skipping integration tests");
        return None;
    }
    let dir = std::env::temp_dir().join(format!("orpheus-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Some(dir)
}

fn decode_all(p: &Path, start: u64, end: Option<u64>) -> (Vec<i32>, crate::audio::decoder::StreamSpec) {
    let mut d = Decoder::open(p, start, end).unwrap_or_else(|e| panic!("{}: {e:#}", p.display()));
    let mut v = Vec::new();
    while let Some(b) = d.next_block().unwrap() {
        v.extend(b);
    }
    (v, d.spec())
}

#[test]
fn lossless_formats_are_bit_exact() {
    let Some(dir) = fixtures() else { return };
    let wav = dir.join("ref.wav");
    // 3 s of 24-bit stereo noise at 96 kHz: worst case for any lossy shortcut.
    assert!(ffmpeg(&["-f", "lavfi", "-i", "anoisesrc=d=3:c=pink:r=96000:a=0.5", "-ac", "2", "-c:a", "pcm_s24le", wav.to_str().unwrap()]));
    let (reference, spec) = decode_all(&wav, 0, None);
    assert_eq!(spec.rate, 96_000);
    assert_eq!(spec.bits, 24);
    assert_eq!(reference.len(), 3 * 96_000 * 2);
    // 24-bit samples sit in the top bits of i32: low byte must be zero.
    assert!(reference.iter().all(|s| s & 0xFF == 0));

    for (ext, codec) in [("flac", "flac"), ("wv", "wavpack"), ("m4a", "alac"), ("aiff", "pcm_s24be")] {
        let f = dir.join(format!("ref.{ext}"));
        assert!(ffmpeg(&["-i", wav.to_str().unwrap(), "-c:a", codec, f.to_str().unwrap()]), "encode {ext}");
        let (got, s) = decode_all(&f, 0, None);
        assert_eq!(s.rate, 96_000, "{ext} rate");
        assert_eq!(got.len(), reference.len(), "{ext} length");
        assert!(got == reference, "{ext} is not bit-exact");
    }
}

#[test]
fn lossy_formats_decode_and_are_gapless() {
    let Some(dir) = fixtures() else { return };
    let wav = dir.join("sine.wav");
    let frames = 44_100 * 2 + 1234; // deliberately not a multiple of any codec frame size
    assert!(ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=f=440:r=44100",
        "-af",
        &format!("atrim=end_sample={frames}"),
        "-ac",
        "2",
        "-c:a",
        "pcm_s16le",
        wav.to_str().unwrap()
    ]));
    let (reference, _) = decode_all(&wav, 0, None);
    assert_eq!(reference.len() / 2, frames);

    // MP3 (LAME header carries encoder delay + padding) and Vorbis must come back sample-exact in length.
    for (ext, codec, extra) in [("mp3", "libmp3lame", "-b:a"), ("ogg", "libvorbis", "-q:a")] {
        let f = dir.join(format!("sine.{ext}"));
        let val = if ext == "mp3" { "320k" } else { "6" };
        assert!(ffmpeg(&["-i", wav.to_str().unwrap(), "-c:a", codec, extra, val, f.to_str().unwrap()]));
        let (got, _) = decode_all(&f, 0, None);
        assert_eq!(got.len() / 2, frames, "{ext} is not gapless (length differs)");
    }
    // Opus goes through the FFmpeg fallback (pre-skip handled there). 48 kHz output.
    let f = dir.join("sine.opus");
    assert!(ffmpeg(&["-i", wav.to_str().unwrap(), "-c:a", "libopus", "-b:a", "128k", f.to_str().unwrap()]));
    let (got, spec) = decode_all(&f, 0, None);
    assert_eq!(spec.rate, 48_000);
    let expected = frames * 48_000 / 44_100;
    assert!((got.len() / 2).abs_diff(expected) < 64, "opus length {} vs {expected}", got.len() / 2);
    // AAC in MP4 decodes (gapless metadata depends on the encoder).
    let f = dir.join("sine.m4a");
    assert!(ffmpeg(&["-i", wav.to_str().unwrap(), "-c:a", "aac", "-b:a", "192k", f.to_str().unwrap()]));
    let (got, _) = decode_all(&f, 0, None);
    assert!((got.len() / 2).abs_diff(frames) < 2048 + 1024);
}

#[test]
fn cue_ranges_decode_exactly_and_scan() {
    let Some(dir) = fixtures() else { return };
    let album = dir.join("lib/Artist - Album");
    std::fs::create_dir_all(&album).unwrap();
    let flac = album.join("Album.flac");
    // 10 s image; tracks at 0, 3.0, and 6.5 s.
    assert!(ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=f=330:r=44100:d=10",
        "-ac",
        "2",
        "-c:a",
        "flac",
        "-metadata",
        "GENRE=Ambient",
        flac.to_str().unwrap()
    ]));
    let cue = "PERFORMER \"Test Artist\"\nTITLE \"Test Album\"\nREM DATE 2001\nFILE \"Album.wav\" WAVE\n  TRACK 01 AUDIO\n    TITLE \"One\"\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    TITLE \"Two\"\n    INDEX 01 00:03:00\n  TRACK 03 AUDIO\n    TITLE \"Three\"\n    INDEX 00 00:06:00\n    INDEX 01 00:06:37\n";
    std::fs::write(album.join("Album.cue"), cue).unwrap();
    // A normal file next to it, and an Opus file in another album.
    assert!(ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=f=500:r=48000:d=2",
        "-c:a",
        "libopus",
        "-metadata",
        "title=Song",
        "-metadata",
        "artist=Other",
        "-metadata",
        "album=Opus Album",
        "-metadata",
        "genre=Jazz",
        dir.join("lib/song.opus").to_str().unwrap()
    ]));

    let mut lib = Library::open(Path::new(":memory:")).unwrap();
    let n = crate::library::scan::scan(&mut lib, &[dir.join("lib")], |_| {}).unwrap();
    assert_eq!(n, 4, "3 cue tracks + 1 opus");
    let tracks = lib.search("cue:yes", "track", None).unwrap();
    assert_eq!(tracks.len(), 3);
    assert_eq!(tracks[0].album, "Test Album");
    assert_eq!(tracks[1].title, "Two");
    assert_eq!(tracks[0].year, Some(2001));
    assert_eq!(tracks[0].genre, "Ambient");
    // "Album.wav" in the sheet resolves to the FLAC.
    assert_eq!(tracks[0].path, flac);
    // Track 2 runs from 3.000 s to track 3's INDEX 00 at 6.000 s.
    let (s, spec) = decode_all(&tracks[1].path, tracks[1].start_ms, tracks[1].end_ms);
    assert_eq!(s.len() / spec.channels as usize, 3 * 44_100);
    // Last track runs to the end of the file.
    let (s, _) = decode_all(&tracks[2].path, tracks[2].start_ms, tracks[2].end_ms);
    let expect = 10 * 44_100 - (6 * 44_100 + 37 * 44_100 / 75);
    assert_eq!(s.len() / 2, expect, "last CUE track must be sample-exact");

    // Rescan is incremental and keeps stats.
    let id = tracks[0].id;
    lib.set_rating(id, 4).unwrap();
    crate::library::scan::scan(&mut lib, &[dir.join("lib")], |_| {}).unwrap();
    assert_eq!(lib.get(id).unwrap().rating, 4);
    assert_eq!(lib.search("genre:jazz", "", None).unwrap()[0].codec, "opus");
}

#[test]
fn replaygain_scan_matches_reference_level() {
    let Some(dir) = fixtures() else { return };
    // FFmpeg's sine source has amplitude 1/8 (-18.06 dBFS). Per BS.1770 a
    // 997 Hz sine peaking at 0 dBFS in one channel reads -3.01 LKFS, so this
    // signal in both channels reads -18.06 LUFS: ReplayGain 2 gain ~ +0.06 dB.
    let f = dir.join("rg.flac");
    assert!(ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=f=997:r=48000:d=10",
        "-af",
        "pan=stereo|c0=c0|c1=c0",
        "-c:a",
        "flac",
        f.to_str().unwrap()
    ]));
    let lib = Library::open(Path::new(":memory:")).unwrap();
    let id = crate::library::scan::add_single(&lib, &f).unwrap()[0];
    let t = lib.get(id).unwrap();
    let s = crate::audio::replaygain::scan_track(&t).unwrap();
    assert!((s.gain.gain_db - 0.06).abs() < 0.2, "gain {}", s.gain.gain_db);
    assert!((s.gain.peak - 0.125).abs() < 0.002, "peak {}", s.gain.peak);
}
