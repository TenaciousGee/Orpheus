// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! CUE sheet parsing: standalone `.cue` files and embedded `CUESHEET` tags.
//!
//! Times in a CUE sheet are `mm:ss:ff` where `ff` is CD frames (1/75 s).
//! Only `INDEX 01` is used as the track start; `INDEX 00` (pre-gap) is kept
//! with the previous track, which is how CD rips are normally played back.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CueTrack {
    pub number: u32,
    pub title: Option<String>,
    pub performer: Option<String>,
    pub songwriter: Option<String>,
    pub isrc: Option<String>,
    /// INDEX 01 position in CD frames (75 per second).
    pub index01: Option<u64>,
    pub index00: Option<u64>,
    /// Name of the FILE this track belongs to.
    pub file: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CueSheet {
    pub title: Option<String>,
    pub performer: Option<String>,
    pub genre: Option<String>,
    pub date: Option<String>,
    pub disc_id: Option<String>,
    pub disc_number: Option<u32>,
    pub rg_album_gain: Option<f32>,
    pub rg_album_peak: Option<f32>,
    pub tracks: Vec<CueTrack>,
    pub files: Vec<String>,
}

/// A track resolved to a time range within a physical audio file.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedCueTrack {
    pub audio_path: PathBuf,
    pub number: u32,
    pub title: String,
    pub performer: Option<String>,
    pub start_ms: u64,
    /// `None` means "to the end of the file".
    pub end_ms: Option<u64>,
}

/// Decode CUE text that may be UTF-8 (with or without BOM) or a legacy
/// single-byte encoding. Legacy bytes are interpreted as Windows-1252/Latin-1.
pub fn decode_text(bytes: &[u8]) -> String {
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(b) {
        Ok(s) => s.to_owned(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

/// CD audio is addressed in frames of 1/75 second (588 samples at 44.1 kHz).
pub const CD_FRAMES_PER_SEC: u64 = 75;
const SECS_PER_MIN: u64 = 60;

fn frames_from_msf(s: &str) -> Option<u64> {
    let mut it = s.trim().split(':');
    let m: u64 = it.next()?.parse().ok()?;
    let sec: u64 = it.next()?.parse().ok()?;
    let f: u64 = it.next()?.parse().ok()?;
    if sec >= SECS_PER_MIN || f >= CD_FRAMES_PER_SEC {
        return None;
    }
    Some((m * SECS_PER_MIN + sec) * CD_FRAMES_PER_SEC + f)
}

/// CD frames to whole milliseconds (rounded down).
pub fn frames_to_ms(frames: u64) -> u64 {
    frames * crate::util::MS_PER_SEC / CD_FRAMES_PER_SEC
}

/// Split a CUE line into its command and arguments, honouring quotes.
fn tokenize(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut had_q = false;
    for c in line.chars() {
        match c {
            '"' => {
                in_q = !in_q;
                had_q = true;
            }
            c if c.is_whitespace() && !in_q => {
                if !cur.is_empty() || had_q {
                    out.push(std::mem::take(&mut cur));
                    had_q = false;
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() || had_q {
        out.push(cur);
    }
    out
}

fn parse_gain(s: &str) -> Option<f32> {
    s.trim().trim_end_matches("dB").trim_end_matches("db").trim().parse().ok()
}

/// Parse a CUE sheet. Unknown commands are ignored, as players commonly do.
pub fn parse(text: &str) -> CueSheet {
    let mut sheet = CueSheet::default();
    let mut cur_file = String::new();
    let mut cur: Option<CueTrack> = None;

    for raw in text.lines() {
        let tok = tokenize(raw);
        if tok.is_empty() {
            continue;
        }
        let cmd = tok[0].to_ascii_uppercase();
        let arg = |i: usize| tok.get(i).cloned();
        match cmd.as_str() {
            "FILE" => {
                // FILE "name" TYPE  (name may contain spaces even unquoted in broken sheets)
                let name = if tok.len() > 2 { tok[1..tok.len() - 1].join(" ") } else { arg(1).unwrap_or_default() };
                cur_file = name.clone();
                sheet.files.push(name);
            }
            "TRACK" => {
                if let Some(t) = cur.take() {
                    sheet.tracks.push(t);
                }
                cur = Some(CueTrack {
                    number: arg(1).and_then(|n| n.parse().ok()).unwrap_or(sheet.tracks.len() as u32 + 1),
                    file: cur_file.clone(),
                    ..Default::default()
                });
            }
            "TITLE" => {
                let v = tok[1..].join(" ");
                match cur.as_mut() {
                    Some(t) => t.title = Some(v),
                    None => sheet.title = Some(v),
                }
            }
            "PERFORMER" => {
                let v = tok[1..].join(" ");
                match cur.as_mut() {
                    Some(t) => t.performer = Some(v),
                    None => sheet.performer = Some(v),
                }
            }
            "SONGWRITER" => {
                if let Some(t) = cur.as_mut() {
                    t.songwriter = Some(tok[1..].join(" "));
                }
            }
            "ISRC" => {
                if let Some(t) = cur.as_mut() {
                    t.isrc = arg(1);
                }
            }
            "INDEX" => {
                if let (Some(t), Some(n), Some(pos)) = (cur.as_mut(), arg(1), arg(2)) {
                    let f = frames_from_msf(&pos);
                    match n.parse::<u32>().unwrap_or(99) {
                        0 => t.index00 = f,
                        1 => t.index01 = f,
                        _ => {}
                    }
                }
            }
            "REM" => {
                let key = arg(1).unwrap_or_default().to_ascii_uppercase();
                let val = if tok.len() > 2 { tok[2..].join(" ") } else { String::new() };
                if cur.is_none() {
                    match key.as_str() {
                        "GENRE" => sheet.genre = Some(val),
                        "DATE" => sheet.date = Some(val),
                        "DISCID" => sheet.disc_id = Some(val),
                        "DISCNUMBER" => sheet.disc_number = val.parse().ok(),
                        "REPLAYGAIN_ALBUM_GAIN" => sheet.rg_album_gain = parse_gain(&val),
                        "REPLAYGAIN_ALBUM_PEAK" => sheet.rg_album_peak = parse_gain(&val),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(t) = cur.take() {
        sheet.tracks.push(t);
    }
    sheet
}

/// Resolve tracks to absolute audio paths and millisecond ranges.
///
/// `base_dir` is the directory of the `.cue` file. For embedded sheets pass
/// `embedded_audio = Some(path)`: every FILE entry then maps to that file.
pub fn resolve(sheet: &CueSheet, base_dir: &Path, embedded_audio: Option<&Path>) -> Vec<ResolvedCueTrack> {
    let mut out = Vec::new();
    for (i, t) in sheet.tracks.iter().enumerate() {
        let Some(start) = t.index01 else { continue };
        let audio_path = match embedded_audio {
            Some(p) => p.to_path_buf(),
            None => resolve_file(base_dir, &t.file),
        };
        // The track ends where the next track on the same file starts.
        let end =
            sheet.tracks.get(i + 1).and_then(|n| if n.file == t.file { n.index00.or(n.index01).filter(|&e| e > start) } else { None });
        out.push(ResolvedCueTrack {
            audio_path,
            number: t.number,
            title: t.title.clone().unwrap_or_else(|| format!("Track {:02}", t.number)),
            performer: t.performer.clone().or_else(|| sheet.performer.clone()),
            start_ms: frames_to_ms(start),
            end_ms: end.map(frames_to_ms),
        });
    }
    out
}

/// CUE files frequently reference a file by a stale name (e.g. "album.wav"
/// after the rip was converted to FLAC). Try the literal name first, then the
/// same stem with any common audio extension, case-insensitively.
pub fn resolve_file(base_dir: &Path, name: &str) -> PathBuf {
    let literal = base_dir.join(name);
    if !crate::vfs::is_remote(base_dir) && literal.exists() {
        return literal;
    }
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    // (Works for SMB folders too: one listing answers both questions.)
    if let Ok(rd) = crate::vfs::list_dir(base_dir) {
        if rd.iter().any(|e| e.path == literal) {
            return literal;
        }
        for e in rd {
            let p = e.path;
            let s = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            if s == stem && crate::model::is_audio_file(&p) {
                return p;
            }
        }
    }
    literal
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = r#"REM GENRE "Jazz"
REM DATE 1959
REM REPLAYGAIN_ALBUM_GAIN -3.50 dB
PERFORMER "Miles Davis"
TITLE "Kind of Blue"
FILE "Kind of Blue.wav" WAVE
  TRACK 01 AUDIO
    TITLE "So What"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Freddie Freeloader"
    PERFORMER "Miles Davis Sextet"
    INDEX 00 09:22:10
    INDEX 01 09:24:00
  TRACK 03 AUDIO
    TITLE "Blue in Green"
    INDEX 01 19:13:37
"#;

    #[test]
    fn parses_header_and_tracks() {
        let s = parse(SHEET);
        assert_eq!(s.title.as_deref(), Some("Kind of Blue"));
        assert_eq!(s.genre.as_deref(), Some("Jazz"));
        assert_eq!(s.date.as_deref(), Some("1959"));
        assert_eq!(s.rg_album_gain, Some(-3.5));
        assert_eq!(s.tracks.len(), 3);
        assert_eq!(s.tracks[1].performer.as_deref(), Some("Miles Davis Sextet"));
        assert_eq!(s.tracks[1].index00, Some((9 * 60 + 22) * 75 + 10));
    }

    #[test]
    fn resolves_ranges_with_pregap() {
        let s = parse(SHEET);
        let r = resolve(&s, Path::new("/x"), None);
        assert_eq!(r[0].start_ms, 0);
        // Track 1 ends at track 2's INDEX 00 (pre-gap belongs to track 1).
        assert_eq!(r[0].end_ms, Some(frames_to_ms((9 * 60 + 22) * 75 + 10)));
        assert_eq!(r[1].start_ms, 564_000);
        assert_eq!(r[2].end_ms, None);
        assert_eq!(r[0].performer.as_deref(), Some("Miles Davis"));
    }

    #[test]
    fn latin1_fallback() {
        let bytes = b"TITLE \"Caf\xe9\"\n";
        assert_eq!(parse(&decode_text(bytes)).title.as_deref(), Some("Caf\u{e9}"));
    }

    #[test]
    fn multi_file_sheet() {
        let t = "FILE \"a.flac\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nFILE \"b.flac\" WAVE\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n";
        let r = resolve(&parse(t), Path::new("/m"), None);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].end_ms, None);
        assert_eq!(r[1].audio_path, PathBuf::from("/m/b.flac"));
    }
}
