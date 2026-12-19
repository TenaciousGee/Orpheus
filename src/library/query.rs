// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Search / autoplaylist query language, compiled to an SQL WHERE clause.
//!
//! ```text
//! miles blue                    free text (title, artist, album, genre, path)
//! artist:"Bill Evans"           field contains
//! artist="Bill Evans"           field equals (case-insensitive)
//! year:1955..1965  year>=1990   numeric ranges and comparisons
//! rating>=4  plays>10  loved:yes  bits:24  rate>=96000  format:flac
//! added<30  played<7            added / last played within N days
//! duration>600                  seconds
//! playlist:"Late Night"         tracks in a playlist (search across playlists)
//! root:Archive  cue:yes  mood:calm  bpm:120..130
//! -genre:christmas              negation
//! jazz OR blues                 alternatives (AND binds tighter than OR)
//! ```

use rusqlite::types::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Compiled {
    pub sql: String,
    pub params: Vec<Value>,
}

fn tokenize(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    for c in q.chars() {
        if c == '"' {
            in_q = !in_q;
            continue;
        }
        if c.is_whitespace() && !in_q {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

enum Kind {
    Text(&'static [&'static str]),
    Num(&'static str),
    Bool(&'static str),
    DaysAgo(&'static str),
    Playlist,
    Cue,
}

fn field(name: &str) -> Option<Kind> {
    Some(match name.to_ascii_lowercase().as_str() {
        "artist" | "a" => Kind::Text(&["artist", "album_artist"]),
        "albumartist" | "aa" => Kind::Text(&["album_artist"]),
        "album" | "al" => Kind::Text(&["album"]),
        "title" | "t" => Kind::Text(&["title"]),
        "genre" | "g" => Kind::Text(&["genre"]),
        "mood" => Kind::Text(&["mood"]),
        "path" | "file" => Kind::Text(&["path"]),
        "root" => Kind::Text(&["root"]),
        "format" | "codec" => Kind::Text(&["codec"]),
        "year" | "y" => Kind::Num("year"),
        "rating" | "r" => Kind::Num("rating"),
        "plays" | "playcount" => Kind::Num("play_count"),
        "rate" | "samplerate" => Kind::Num("sample_rate"),
        "bits" | "bitdepth" => Kind::Num("bits"),
        "bpm" => Kind::Num("bpm"),
        "track" => Kind::Num("track_no"),
        "disc" => Kind::Num("disc_no"),
        "duration" | "length" => Kind::Num("duration_ms/1000"),
        "loved" | "love" => Kind::Bool("loved"),
        "added" => Kind::DaysAgo("added"),
        "played" | "lastplayed" => Kind::DaysAgo("last_played"),
        "playlist" | "pl" => Kind::Playlist,
        "cue" => Kind::Cue,
        _ => return None,
    })
}

fn num(s: &str) -> Option<f64> {
    let s = s.trim_end_matches(['k', 'K']);
    s.parse::<f64>().ok()
}

fn compile_term(tok: &str, now: i64, params: &mut Vec<Value>) -> Option<String> {
    let (neg, tok) = match tok.strip_prefix('-') {
        Some(t) if !t.is_empty() => (true, t),
        _ => (false, tok),
    };
    let ops = [">=", "<=", "!=", ":", "=", ">", "<"];
    let mut split = None;
    for (i, c) in tok.char_indices() {
        if let Some(op) = ops.iter().find(|op| tok[i..].starts_with(**op)) {
            split = Some((i, *op));
            break;
        }
        if !c.is_alphanumeric() {
            break;
        }
    }
    let sql = match split.and_then(|(i, op)| field(&tok[..i]).map(|k| (k, op, &tok[i + op.len()..]))) {
        None => {
            // Free text.
            params.push(Value::Text(format!("%{}%", tok)));
            let p = params.len();
            format!(
                "(title LIKE ?{p} OR artist LIKE ?{p} OR album LIKE ?{p} OR album_artist LIKE ?{p} OR genre LIKE ?{p} OR path LIKE ?{p})"
            )
        }
        Some((Kind::Text(cols), op, v)) => {
            let (pat, cmp) = if op == "=" {
                (v.to_string(), "LIKE")
            } else if op == "!=" {
                (v.to_string(), "NOT LIKE")
            } else {
                (format!("%{v}%"), "LIKE")
            };
            params.push(Value::Text(pat));
            let p = params.len();
            let parts: Vec<String> = cols.iter().map(|c| format!("{c} {cmp} ?{p}")).collect();
            format!("({})", parts.join(if cmp == "NOT LIKE" { " AND " } else { " OR " }))
        }
        Some((Kind::Num(col), op, v)) => {
            if let Some((a, b)) = v.split_once("..") {
                let (a, b) = (num(a)?, num(b)?);
                params.push(Value::Real(a));
                params.push(Value::Real(b));
                format!("({col} BETWEEN ?{} AND ?{})", params.len() - 1, params.len())
            } else {
                let n = num(v)?;
                params.push(Value::Real(n));
                let op = match op {
                    ":" => "=",
                    o => o,
                };
                format!("({col} {op} ?{})", params.len())
            }
        }
        Some((Kind::Bool(col), _, v)) => {
            let yes = matches!(v.to_ascii_lowercase().as_str(), "yes" | "y" | "true" | "1" | "");
            format!("({col} = {})", yes as i32)
        }
        Some((Kind::DaysAgo(col), op, v)) => {
            let days = num(v.trim_end_matches('d'))?;
            let t = now - (days * 86_400.0) as i64;
            params.push(Value::Integer(t));
            // "added<30" = within the last 30 days = timestamp > now-30d.
            let op = match op {
                "<" | "<=" | ":" | "=" => ">=",
                _ => "<",
            };
            format!("({col} {op} ?{})", params.len())
        }
        Some((Kind::Playlist, _, v)) => {
            params.push(Value::Text(format!("%{v}%")));
            format!(
                "(id IN (SELECT pi.track_id FROM playlist_items pi JOIN playlists p ON p.id = pi.playlist_id WHERE p.name LIKE ?{}))",
                params.len()
            )
        }
        Some((Kind::Cue, _, v)) => {
            let yes = !matches!(v.to_ascii_lowercase().as_str(), "no" | "n" | "false" | "0");
            format!("(cue_index {} 0)", if yes { ">" } else { "=" })
        }
    };
    Some(if neg { format!("NOT {sql}") } else { sql })
}

/// Turn a search query (see the README for its language) into SQL and parameters. `now` is for relative dates like "added<30".
pub fn compile(q: &str, now: i64) -> Compiled {
    let mut params = Vec::new();
    let mut groups: Vec<Vec<String>> = vec![Vec::new()];
    for tok in tokenize(q) {
        if tok == "OR" || tok == "|" {
            groups.push(Vec::new());
            continue;
        }
        if let Some(c) = compile_term(&tok, now, &mut params) {
            groups.last_mut().expect("groups starts with one entry and only grows").push(c);
        }
    }
    let ors: Vec<String> = groups.into_iter().filter(|g| !g.is_empty()).map(|g| format!("({})", g.join(" AND "))).collect();
    let sql = if ors.is_empty() { "1".to_string() } else { ors.join(" OR ") };
    Compiled { sql: format!("present = 1 AND ({sql})"), params }
}

/// Parse a sort spec like "artist, year desc, album, disc, track" into ORDER BY.
pub fn order_by(spec: &str) -> String {
    let mut parts = Vec::new();
    for p in spec.split(',') {
        let mut w = p.split_whitespace();
        let Some(f) = w.next() else { continue };
        let desc = w.next().map(|d| d.eq_ignore_ascii_case("desc")).unwrap_or(false);
        let col = match f.to_ascii_lowercase().as_str() {
            "random" | "shuffle" => {
                parts.push("RANDOM()".to_string());
                continue;
            }
            "artist" => "COALESCE(NULLIF(album_artist,''), artist) COLLATE NOCASE",
            "trackartist" => "artist COLLATE NOCASE",
            "album" => "album COLLATE NOCASE",
            "title" => "title COLLATE NOCASE",
            "year" => "year",
            "disc" => "disc_no",
            "track" => "track_no, cue_index",
            "rating" => "rating",
            "plays" => "play_count",
            "added" => "added",
            "played" => "last_played",
            "duration" => "duration_ms",
            "genre" => "genre COLLATE NOCASE",
            "path" => "path, cue_index",
            _ => continue,
        };
        parts.push(format!("{col}{}", if desc { " DESC" } else { "" }));
    }
    if parts.is_empty() {
        "COALESCE(NULLIF(album_artist,''), artist) COLLATE NOCASE, year, album COLLATE NOCASE, disc_no, track_no, cue_index, path".into()
    } else {
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_text_and_fields() {
        let c = compile("miles artist:\"Bill Evans\" year:1955..1965 -genre:xmas", 0);
        assert!(c.sql.contains("title LIKE ?1"));
        assert!(c.sql.contains("artist LIKE ?2 OR album_artist LIKE ?2"));
        assert!(c.sql.contains("year BETWEEN ?3 AND ?4"));
        assert!(c.sql.contains("NOT (genre LIKE ?5)"));
        assert_eq!(c.params.len(), 5);
    }

    #[test]
    fn or_groups() {
        let c = compile("genre:jazz OR genre:blues rating>=4", 0);
        assert!(c.sql.contains(") OR ("));
        assert!(c.sql.contains("rating >= ?3"));
    }

    #[test]
    fn empty_query_matches_all() {
        assert_eq!(compile("  ", 0).sql, "present = 1 AND (1)");
    }

    #[test]
    fn sort_spec() {
        assert_eq!(order_by("year desc, title"), "year DESC, title COLLATE NOCASE");
    }
}
