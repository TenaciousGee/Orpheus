// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Music library database (SQLite).
//!
//! Writes return `Result` so callers can tell the user when one fails.
//! Lookups used while drawing the UI return plain values; a database error
//! there is logged (see [`logged`]) and treated as "nothing found", since
//! there is nothing better to draw.

pub mod query;
pub mod scan;
pub mod sources;
pub mod tags;

use crate::model::{Track, TrackId};
use crate::util::now_unix_secs;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const COLS: &str = "id, path, cue_path, cue_index, start_ms, end_ms, title, artist, album, album_artist, genre, mood, bpm, year, track_no, disc_no, duration_ms, sample_rate, bits, channels, codec, bitrate, rg_track_gain, rg_track_peak, rg_album_gain, rg_album_peak, rating, play_count, loved, last_played, added, mtime, root, present";

#[derive(Debug, Clone, PartialEq)]
pub enum PlaylistKind {
    Static,
    /// Saved query, evaluated live.
    Auto {
        query: String,
        sort: String,
        limit: Option<u32>,
    },
}

#[derive(Debug, Clone)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub kind: PlaylistKind,
    pub count: u32,
}

pub struct Library {
    pub conn: Connection,
}

/// Where the library database lives.
pub fn db_path() -> PathBuf {
    crate::config::data_dir().join(crate::config::LIBRARY_DB_FILE)
}

/// A moved file must score at least this to be taken as the same song
/// (see [`Library::find_moved`]).
const MIN_MOVED_MATCH_SCORE: i32 = 8;
/// Ratings run from 0 (unrated) to this many stars.
pub const MAX_RATING_STARS: u8 = 5;

/// Log a failed lookup and carry on without its result.
fn logged<T>(what: &str, r: rusqlite::Result<T>) -> Option<T> {
    r.map_err(|e| log::warn!("library: {what}: {e}")).ok()
}

fn row_to_track(r: &Row) -> rusqlite::Result<Track> {
    Ok(Track {
        id: r.get(0)?,
        path: PathBuf::from(r.get::<_, String>(1)?),
        cue_path: r.get::<_, Option<String>>(2)?.map(PathBuf::from),
        cue_index: r.get::<_, i64>(3).map(|v| if v > 0 { Some(v as u32) } else { None })?,
        start_ms: r.get::<_, i64>(4)? as u64,
        end_ms: r.get::<_, Option<i64>>(5)?.map(|v| v as u64),
        title: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
        artist: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
        album: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
        album_artist: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
        genre: r.get::<_, Option<String>>(10)?.unwrap_or_default(),
        mood: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
        bpm: r.get(12)?,
        year: r.get(13)?,
        track_no: r.get(14)?,
        disc_no: r.get(15)?,
        duration_ms: r.get::<_, i64>(16)? as u64,
        sample_rate: r.get::<_, i64>(17)? as u32,
        bits: r.get(18)?,
        channels: r.get::<_, i64>(19)? as u16,
        codec: r.get::<_, Option<String>>(20)?.unwrap_or_default(),
        bitrate_kbps: r.get(21)?,
        rg_track_gain: r.get(22)?,
        rg_track_peak: r.get(23)?,
        rg_album_gain: r.get(24)?,
        rg_album_peak: r.get(25)?,
        rating: r.get::<_, i64>(26)? as u8,
        play_count: r.get::<_, i64>(27)? as u32,
        loved: r.get::<_, i64>(28)? != 0,
        last_played: r.get(29)?,
        added: r.get::<_, Option<i64>>(30)?.unwrap_or(0),
        mtime: r.get::<_, Option<i64>>(31)?.unwrap_or(0),
        root: r.get::<_, Option<String>>(32)?.unwrap_or_default(),
        missing: r.get::<_, Option<i64>>(33)?.map(|p| p == 0).unwrap_or(false),
    })
}

impl Library {
    /// Open (or create) a library database, upgrading its schema if needed.
    pub fn open(path: &Path) -> Result<Library> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA busy_timeout=5000;
             CREATE TABLE IF NOT EXISTS tracks(
                id INTEGER PRIMARY KEY,
                path TEXT NOT NULL, cue_path TEXT, cue_index INTEGER NOT NULL DEFAULT 0,
                start_ms INTEGER NOT NULL DEFAULT 0, end_ms INTEGER,
                title TEXT, artist TEXT, album TEXT, album_artist TEXT, genre TEXT, mood TEXT, bpm REAL,
                year INTEGER, track_no INTEGER, disc_no INTEGER,
                duration_ms INTEGER NOT NULL DEFAULT 0, sample_rate INTEGER NOT NULL DEFAULT 0, bits INTEGER,
                channels INTEGER NOT NULL DEFAULT 2, codec TEXT, bitrate INTEGER,
                rg_track_gain REAL, rg_track_peak REAL, rg_album_gain REAL, rg_album_peak REAL,
                rating INTEGER NOT NULL DEFAULT 0, play_count INTEGER NOT NULL DEFAULT 0, loved INTEGER NOT NULL DEFAULT 0,
                last_played INTEGER, added INTEGER, mtime INTEGER, root TEXT, present INTEGER NOT NULL DEFAULT 1,
                UNIQUE(path, cue_index));
             CREATE INDEX IF NOT EXISTS tracks_artist ON tracks(album_artist, artist);
             CREATE INDEX IF NOT EXISTS tracks_album ON tracks(album);
             CREATE INDEX IF NOT EXISTS tracks_genre ON tracks(genre);
             CREATE TABLE IF NOT EXISTS playlists(
                id INTEGER PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL DEFAULT 'static',
                query TEXT, sort TEXT, lim INTEGER, created INTEGER);
             CREATE TABLE IF NOT EXISTS playlist_items(
                playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
                pos INTEGER NOT NULL, track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE);
             CREATE INDEX IF NOT EXISTS pli ON playlist_items(playlist_id, pos);
             PRAGMA foreign_keys=ON;",
        )?;
        Ok(Library { conn })
    }

    /// Open the user's library. Each thread that needs one opens its own connection.
    pub fn open_default() -> Result<Library> {
        Library::open(&db_path())
    }

    /// Insert or update a track, preserving user statistics.
    pub fn upsert(&self, t: &Track) -> Result<TrackId> {
        upsert_conn(&self.conn, t)
    }

    /// One track by id.
    pub fn get(&self, id: TrackId) -> Option<Track> {
        logged("get", self.conn.query_row(&format!("SELECT {COLS} FROM tracks WHERE id=?1"), [id], row_to_track).optional()).flatten()
    }

    /// Look for a track that has moved: a present track with the same title
    /// and (ideally) the same artist, album and length, or failing that the
    /// same file name. Returns the best match, if a convincing one exists.
    pub fn find_moved(&self, gone: &Track) -> Option<TrackId> {
        let norm = |s: &str| s.trim().to_lowercase();
        let title = norm(&gone.display_title());
        let file = gone.path.file_name().map(|f| f.to_string_lossy().to_lowercase());
        let mut stmt = logged(
            "find_moved",
            self.conn.prepare_cached(&format!(
                "SELECT {COLS} FROM tracks WHERE present=1 AND id<>?1 AND (lower(trim(title))=?2 OR lower(path) LIKE ?3)"
            )),
        )?;
        let like = format!("%/{}", file.clone().unwrap_or_default());
        let cands: Vec<Track> =
            logged("find_moved", stmt.query_map(params![gone.id, title, like], row_to_track).and_then(|rows| rows.collect()))?;
        let mut best: Option<(i32, TrackId)> = None;
        for c in cands {
            let mut score = 0;
            if norm(&c.display_title()) == title {
                score += 4;
            }
            if norm(c.display_artist()) == norm(gone.display_artist()) {
                score += 3;
            }
            if norm(&c.album) == norm(&gone.album) {
                score += 2;
            }
            if c.cue_index == gone.cue_index {
                score += 1;
            }
            let dd = c.duration_ms.abs_diff(gone.duration_ms);
            if gone.duration_ms > 0 && dd <= 2000 {
                score += 3;
            } else if gone.duration_ms > 0 && dd > 10_000 {
                score -= 4;
            }
            if file.is_some() && c.path.file_name().map(|f| f.to_string_lossy().to_lowercase()) == file {
                score += 3;
            }
            if score >= MIN_MOVED_MATCH_SCORE && best.is_none_or(|b| score > b.0) {
                best = Some((score, c.id));
            }
        }
        best.map(|b| b.1)
    }

    /// Carry over ratings, play counts and loved status from a gone track to its new copy.
    pub fn carry_stats(&self, from: TrackId, to: TrackId) -> Result<()> {
        self.conn.execute(
            "UPDATE tracks SET rating=MAX(rating,(SELECT rating FROM tracks WHERE id=?1)),
                 play_count=play_count+(SELECT play_count FROM tracks WHERE id=?1),
                 loved=MAX(loved,(SELECT loved FROM tracks WHERE id=?1)),
                 last_played=MAX(COALESCE(last_played,0),COALESCE((SELECT last_played FROM tracks WHERE id=?1),0))
             WHERE id=?2",
            params![from, to],
        )?;
        // Only once: the old entry keeps nothing to carry again.
        self.conn.execute("UPDATE tracks SET play_count=0, rating=0, loved=0 WHERE id=?1", [from])?;
        Ok(())
    }

    /// Make the library's songs from one network source (`root`) match
    /// `tracks`: new and changed songs are stored, and songs the source no
    /// longer has are hidden rather than deleted, so their ratings, play
    /// counts and playlist places come back if they return. One transaction.
    pub fn replace_source_tracks(&mut self, root: &str, tracks: &[Track]) -> Result<()> {
        let seen: HashSet<String> = tracks.iter().map(|t| t.path.to_string_lossy().into_owned()).collect();
        let tx = self.conn.transaction()?;
        for t in tracks {
            upsert_conn(&tx, t)?;
        }
        let gone: Vec<String> = {
            let mut st = tx.prepare("SELECT path FROM tracks WHERE root=?1 AND present=1")?;
            let paths = st.query_map([root], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
            paths.into_iter().filter(|p| !seen.contains(p)).collect()
        };
        for p in gone {
            tx.execute("UPDATE tracks SET present=0 WHERE path=?1", [p])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// One `SELECT COUNT(*) ...` result; 0 (logged) if the query fails.
    fn count_where(&self, what: &str, sql: &str, params: impl rusqlite::Params) -> u64 {
        logged(what, self.conn.query_row(sql, params, |r| r.get::<_, i64>(0))).unwrap_or(0).max(0) as u64
    }

    pub fn missing_count(&self) -> u64 {
        self.count_where("missing_count", "SELECT COUNT(*) FROM tracks WHERE present=0", [])
    }

    /// How many playlists contain songs whose files have gone.
    pub fn playlists_with_missing(&self) -> usize {
        self.count_where(
            "playlists_with_missing",
            "SELECT COUNT(DISTINCT pi.playlist_id) FROM playlist_items pi JOIN tracks t ON t.id=pi.track_id WHERE t.present=0",
            [],
        ) as usize
    }

    /// Note that a file has gone (found when trying to play it).
    pub fn mark_missing(&self, id: TrackId) -> Result<()> {
        self.conn.execute("UPDATE tracks SET present=0 WHERE id=?1", [id])?;
        Ok(())
    }

    /// Tracks by id, in the order given.
    pub fn get_many(&self, ids: &[TrackId]) -> Vec<Track> {
        // Ids that no longer exist (deleted since) are simply left out.
        let Some(mut stmt) = logged("get_many", self.conn.prepare_cached(&format!("SELECT {COLS} FROM tracks WHERE id=?1"))) else {
            return Vec::new();
        };
        ids.iter().filter_map(|id| logged("get_many", stmt.query_row([id], row_to_track).optional()).flatten()).collect()
    }

    /// A track by file (and CUE index, 0 for whole files).
    pub fn find_by_path(&self, path: &Path, cue_index: u32) -> Option<Track> {
        logged(
            "find_by_path",
            self.conn
                .query_row(
                    &format!("SELECT {COLS} FROM tracks WHERE path=?1 AND cue_index=?2"),
                    params![path.to_string_lossy(), cue_index],
                    row_to_track,
                )
                .optional(),
        )
        .flatten()
    }

    /// Run a search query with an optional sort spec and limit.
    pub fn search(&self, q: &str, sort: &str, limit: Option<u32>) -> Result<Vec<Track>> {
        let c = query::compile(q, now_unix_secs());
        let mut sql = format!("SELECT {COLS} FROM tracks WHERE {} ORDER BY {}", c.sql, query::order_by(sort));
        if let Some(l) = limit {
            sql.push_str(&format!(" LIMIT {l}"));
        }
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(c.params.iter()), row_to_track)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Songs present under one library root (a folder, share or server).
    pub fn count_in_root(&self, root: &str) -> u64 {
        self.count_where("count_in_root", "SELECT COUNT(*) FROM tracks WHERE present=1 AND root=?1", [root])
    }

    /// Songs present in the library.
    pub fn count(&self) -> u64 {
        self.count_where("count", "SELECT COUNT(*) FROM tracks WHERE present=1", [])
    }

    // ---- Stats -----------------------------------------------------------

    pub fn set_rating(&self, id: TrackId, rating: u8) -> Result<()> {
        self.conn.execute("UPDATE tracks SET rating=?2 WHERE id=?1", params![id, rating.min(MAX_RATING_STARS)])?;
        Ok(())
    }

    pub fn set_loved(&self, id: TrackId, loved: bool) -> Result<()> {
        self.conn.execute("UPDATE tracks SET loved=?2 WHERE id=?1", params![id, loved as i32])?;
        Ok(())
    }

    pub fn record_play(&self, id: TrackId) -> Result<()> {
        self.conn.execute("UPDATE tracks SET play_count=play_count+1, last_played=?2 WHERE id=?1", params![id, now_unix_secs()])?;
        Ok(())
    }

    /// Store measured ReplayGain: track gain and peak, and album values when known.
    pub fn set_replaygain(&self, id: TrackId, tg: f32, tp: f32, ag: Option<f32>, ap: Option<f32>) -> Result<()> {
        self.conn.execute(
            "UPDATE tracks SET rg_track_gain=?2, rg_track_peak=?3, rg_album_gain=COALESCE(?4, rg_album_gain), rg_album_peak=COALESCE(?5, rg_album_peak) WHERE id=?1",
            params![id, tg, tp, ag, ap],
        )?;
        Ok(())
    }

    // ---- Playlists -------------------------------------------------------

    /// Every playlist, auto-playlists first, then by name.
    pub fn playlists(&self) -> Result<Vec<Playlist>> {
        let mut st = self.conn.prepare(
            "SELECT p.id, p.name, p.kind, p.query, p.sort, p.lim, (SELECT COUNT(*) FROM playlist_items i WHERE i.playlist_id=p.id)
             FROM playlists p ORDER BY p.kind DESC, p.name COLLATE NOCASE",
        )?;
        let v = st
            .query_map([], |r| {
                let kind: String = r.get(2)?;
                Ok(Playlist {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    kind: if kind == "auto" {
                        PlaylistKind::Auto {
                            query: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                            sort: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                            limit: r.get(5)?,
                        }
                    } else {
                        PlaylistKind::Static
                    },
                    count: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn playlist(&self, id: i64) -> Option<Playlist> {
        match self.playlists() {
            Ok(all) => all.into_iter().find(|p| p.id == id),
            Err(e) => {
                log::warn!("library: playlists: {e:#}");
                None
            }
        }
    }

    pub fn create_playlist(&self, name: &str, kind: &PlaylistKind) -> Result<i64> {
        match kind {
            PlaylistKind::Static => {
                self.conn.execute("INSERT INTO playlists(name, kind, created) VALUES(?1,'static',?2)", params![name, now_unix_secs()])?
            }
            PlaylistKind::Auto { query, sort, limit } => self.conn.execute(
                "INSERT INTO playlists(name, kind, query, sort, lim, created) VALUES(?1,'auto',?2,?3,?4,?5)",
                params![name, query, sort, limit, now_unix_secs()],
            )?,
        };
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_autoplaylist(&self, id: i64, query: &str, sort: &str, limit: Option<u32>) -> Result<()> {
        self.conn.execute("UPDATE playlists SET query=?2, sort=?3, lim=?4 WHERE id=?1", params![id, query, sort, limit])?;
        Ok(())
    }

    pub fn rename_playlist(&self, id: i64, name: &str) -> Result<()> {
        self.conn.execute("UPDATE playlists SET name=?2 WHERE id=?1", params![id, name])?;
        Ok(())
    }

    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM playlist_items WHERE playlist_id=?1", [id])?;
        self.conn.execute("DELETE FROM playlists WHERE id=?1", [id])?;
        Ok(())
    }

    /// A static playlist's tracks, in order.
    pub fn playlist_track_ids(&self, id: i64) -> Result<Vec<TrackId>> {
        let mut st = self.conn.prepare("SELECT track_id FROM playlist_items WHERE playlist_id=?1 ORDER BY pos")?;
        let v = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Resolve a playlist to tracks (evaluating autoplaylists live).
    pub fn playlist_tracks(&self, id: i64) -> Result<Vec<Track>> {
        match self.playlist(id).map(|p| p.kind) {
            Some(PlaylistKind::Auto { query, sort, limit }) => self.search(&query, &sort, limit),
            Some(PlaylistKind::Static) => Ok(self.get_many(&self.playlist_track_ids(id)?)),
            None => Ok(Vec::new()),
        }
    }

    /// Add tracks to the end of a playlist.
    pub fn append_to_playlist(&mut self, id: i64, tracks: &[TrackId]) -> Result<()> {
        let tx = self.conn.transaction()?;
        let start: i64 = tx.query_row("SELECT COALESCE(MAX(pos)+1, 0) FROM playlist_items WHERE playlist_id=?1", [id], |r| r.get(0))?;
        for (i, t) in tracks.iter().enumerate() {
            tx.execute("INSERT INTO playlist_items(playlist_id, pos, track_id) VALUES(?1,?2,?3)", params![id, start + i as i64, t])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Replace a playlist's contents (after reordering or removing).
    pub fn set_playlist_tracks(&mut self, id: i64, tracks: &[TrackId]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM playlist_items WHERE playlist_id=?1", [id])?;
        for (i, t) in tracks.iter().enumerate() {
            tx.execute("INSERT INTO playlist_items(playlist_id, pos, track_id) VALUES(?1,?2,?3)", params![id, i as i64, t])?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// Insert or update a track on any connection (or transaction), preserving user statistics.
pub fn upsert_conn(conn: &Connection, t: &Track) -> Result<TrackId> {
    conn.execute(
            "INSERT INTO tracks(path, cue_path, cue_index, start_ms, end_ms, title, artist, album, album_artist, genre, mood, bpm, year, track_no, disc_no,
            duration_ms, sample_rate, bits, channels, codec, bitrate, rg_track_gain, rg_track_peak, rg_album_gain, rg_album_peak, added, mtime, root, present)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28,1)
         ON CONFLICT(path, cue_index) DO UPDATE SET
            cue_path=excluded.cue_path, start_ms=excluded.start_ms, end_ms=excluded.end_ms, title=excluded.title, artist=excluded.artist,
            album=excluded.album, album_artist=excluded.album_artist, genre=excluded.genre, mood=excluded.mood, bpm=excluded.bpm, year=excluded.year,
            track_no=excluded.track_no, disc_no=excluded.disc_no, duration_ms=excluded.duration_ms, sample_rate=excluded.sample_rate,
            bits=excluded.bits, channels=excluded.channels, codec=excluded.codec, bitrate=excluded.bitrate,
            rg_track_gain=COALESCE(excluded.rg_track_gain, rg_track_gain), rg_track_peak=COALESCE(excluded.rg_track_peak, rg_track_peak),
            rg_album_gain=COALESCE(excluded.rg_album_gain, rg_album_gain), rg_album_peak=COALESCE(excluded.rg_album_peak, rg_album_peak),
            mtime=excluded.mtime, root=excluded.root, present=1",
        params![
            t.path.to_string_lossy(),
            t.cue_path.as_ref().map(|p| p.to_string_lossy().into_owned()),
            t.cue_index.unwrap_or(0),
            t.start_ms as i64,
            t.end_ms.map(|v| v as i64),
            t.title,
            t.artist,
            t.album,
            t.album_artist,
            t.genre,
            t.mood,
            t.bpm,
            t.year,
            t.track_no,
            t.disc_no,
            t.duration_ms as i64,
            t.sample_rate,
            t.bits,
            t.channels,
            t.codec,
            t.bitrate_kbps,
            t.rg_track_gain,
            t.rg_track_peak,
            t.rg_album_gain,
            t.rg_album_peak,
            if t.added > 0 { t.added } else { now_unix_secs() },
            t.mtime,
            t.root,
        ],
    )?;
    let id = conn.query_row(
        "SELECT id FROM tracks WHERE path=?1 AND cue_index=?2",
        params![t.path.to_string_lossy(), t.cue_index.unwrap_or(0)],
        |r| r.get(0),
    )?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Library {
        Library::open(Path::new(":memory:")).unwrap()
    }

    fn t(path: &str, artist: &str, album: &str, title: &str, year: i32) -> Track {
        Track {
            path: path.into(),
            artist: artist.into(),
            album: album.into(),
            title: title.into(),
            year: Some(year),
            genre: "Jazz".into(),
            ..Default::default()
        }
    }

    #[test]
    fn upsert_preserves_stats() {
        let lib = mem();
        let id = lib.upsert(&t("/m/a.flac", "Miles Davis", "Kind of Blue", "So What", 1959)).unwrap();
        lib.set_rating(id, 5).unwrap();
        lib.record_play(id).unwrap();
        let id2 = lib.upsert(&t("/m/a.flac", "Miles Davis", "Kind of Blue", "So What (remaster)", 1959)).unwrap();
        assert_eq!(id, id2);
        let got = lib.get(id).unwrap();
        assert_eq!(got.rating, 5);
        assert_eq!(got.play_count, 1);
        assert_eq!(got.title, "So What (remaster)");
    }

    #[test]
    fn search_and_playlists() {
        let mut lib = mem();
        let a = lib.upsert(&t("/m/a.flac", "Miles Davis", "Kind of Blue", "So What", 1959)).unwrap();
        let b = lib.upsert(&t("/m/b.flac", "Bill Evans", "Waltz for Debby", "My Foolish Heart", 1961)).unwrap();
        lib.upsert(&t("/m/c.flac", "Radiohead", "OK Computer", "Airbag", 1997)).unwrap();
        assert_eq!(lib.search("year<1970", "", None).unwrap().len(), 2);
        assert_eq!(lib.search("evans", "", None).unwrap()[0].id, b);
        let pl = lib.create_playlist("Late Night", &PlaylistKind::Static).unwrap();
        lib.append_to_playlist(pl, &[b, a]).unwrap();
        assert_eq!(lib.playlist_track_ids(pl).unwrap(), vec![b, a]);
        assert_eq!(lib.search("playlist:late", "", None).unwrap().len(), 2);
        let auto = lib.create_playlist("Old", &PlaylistKind::Auto { query: "year<1960".into(), sort: "".into(), limit: None }).unwrap();
        assert_eq!(lib.playlist_tracks(auto).unwrap().len(), 1);
    }
}
