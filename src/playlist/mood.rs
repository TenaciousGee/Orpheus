//! Genre / mood playlist generator.
//!
//! Scores every library track against a mood profile using the signals that
//! are actually present in typical libraries: genre keywords, explicit MOOD
//! and BPM tags, loudness (from ReplayGain), rating, loved status and how
//! recently it was played. Tracks are then drawn by weighted random sampling
//! with an artist-spread constraint so the result feels curated, not clumped.

use crate::model::{now_unix, Track, TrackId};
use rand::Rng;
use std::collections::HashMap;

pub struct Mood {
    pub name: &'static str,
    pub icon: &'static str,
    /// Genre keywords (substring match, lower-case) and their weight.
    pub genres: &'static [(&'static str, f32)],
    /// MOOD tag keywords.
    pub tags: &'static [&'static str],
    pub bpm: Option<(f32, f32)>,
    /// Preference for loudness: +1 loud/energetic, -1 quiet, 0 indifferent.
    pub energy: f32,
}

pub const MOODS: &[Mood] = &[
    Mood {
        name: "Chill",
        icon: "\u{2601}",
        genres: &[
            ("ambient", 1.0),
            ("downtempo", 1.0),
            ("chill", 1.0),
            ("lounge", 0.9),
            ("trip hop", 0.9),
            ("trip-hop", 0.9),
            ("bossa", 0.8),
            ("jazz", 0.5),
            ("acoustic", 0.6),
            ("folk", 0.4),
            ("lo-fi", 1.0),
            ("soul", 0.4),
        ],
        tags: &["chill", "relax", "calm", "mellow", "laid"],
        bpm: Some((60.0, 105.0)),
        energy: -0.6,
    },
    Mood {
        name: "Energetic",
        icon: "\u{26a1}",
        genres: &[
            ("rock", 0.7),
            ("punk", 1.0),
            ("metal", 0.9),
            ("electro", 0.8),
            ("drum and bass", 1.0),
            ("dnb", 1.0),
            ("house", 0.8),
            ("techno", 0.9),
            ("hip hop", 0.6),
            ("dance", 0.9),
            ("edm", 1.0),
            ("big beat", 1.0),
        ],
        tags: &["energetic", "upbeat", "aggressive", "power"],
        bpm: Some((118.0, 180.0)),
        energy: 0.8,
    },
    Mood {
        name: "Focus",
        icon: "\u{25ce}",
        genres: &[
            ("classical", 1.0),
            ("ambient", 0.9),
            ("minimal", 0.9),
            ("piano", 0.9),
            ("modern classical", 1.0),
            ("post-rock", 0.7),
            ("soundtrack", 0.7),
            ("instrumental", 0.9),
            ("idm", 0.7),
            ("baroque", 0.9),
        ],
        tags: &["focus", "study", "instrumental", "calm"],
        bpm: Some((50.0, 120.0)),
        energy: -0.3,
    },
    Mood {
        name: "Melancholy",
        icon: "\u{263e}",
        genres: &[
            ("indie", 0.6),
            ("slowcore", 1.0),
            ("sadcore", 1.0),
            ("singer-songwriter", 0.8),
            ("folk", 0.6),
            ("shoegaze", 0.7),
            ("blues", 0.6),
            ("post-rock", 0.6),
            ("dream pop", 0.7),
            ("chamber", 0.6),
        ],
        tags: &["sad", "melancholy", "melancholic", "dark", "bittersweet", "moody"],
        bpm: Some((55.0, 110.0)),
        energy: -0.5,
    },
    Mood {
        name: "Happy",
        icon: "\u{2600}",
        genres: &[
            ("pop", 0.8),
            ("funk", 0.9),
            ("disco", 1.0),
            ("motown", 1.0),
            ("soul", 0.7),
            ("reggae", 0.8),
            ("ska", 0.8),
            ("indie pop", 0.9),
            ("afrobeat", 0.9),
            ("latin", 0.8),
        ],
        tags: &["happy", "uplifting", "cheerful", "feel good", "joy"],
        bpm: Some((95.0, 135.0)),
        energy: 0.4,
    },
    Mood {
        name: "Late Night",
        icon: "\u{2605}",
        genres: &[
            ("jazz", 1.0),
            ("cool jazz", 1.0),
            ("blues", 0.7),
            ("soul", 0.7),
            ("r&b", 0.8),
            ("neo soul", 0.9),
            ("trip hop", 0.9),
            ("downtempo", 0.8),
            ("noir", 1.0),
        ],
        tags: &["night", "smooth", "sensual", "smoky"],
        bpm: Some((60.0, 110.0)),
        energy: -0.4,
    },
    Mood {
        name: "Party",
        icon: "\u{266b}",
        genres: &[
            ("dance", 1.0),
            ("house", 1.0),
            ("disco", 1.0),
            ("pop", 0.7),
            ("hip hop", 0.8),
            ("funk", 0.8),
            ("electro", 0.8),
            ("reggaeton", 1.0),
            ("garage", 0.9),
        ],
        tags: &["party", "dance", "groovy"],
        bpm: Some((110.0, 132.0)),
        energy: 0.9,
    },
    Mood {
        name: "Romantic",
        icon: "\u{2665}",
        genres: &[
            ("soul", 0.9),
            ("r&b", 0.9),
            ("bossa", 0.9),
            ("jazz vocal", 1.0),
            ("ballad", 1.0),
            ("crooner", 1.0),
            ("chanson", 0.8),
            ("easy listening", 0.7),
        ],
        tags: &["romantic", "love", "tender", "sensual"],
        bpm: Some((60.0, 105.0)),
        energy: -0.3,
    },
    Mood {
        name: "Epic",
        icon: "\u{2694}",
        genres: &[
            ("soundtrack", 1.0),
            ("score", 1.0),
            ("symphonic", 1.0),
            ("post-rock", 0.8),
            ("progressive", 0.8),
            ("orchestral", 1.0),
            ("power metal", 0.7),
            ("opera", 0.6),
        ],
        tags: &["epic", "cinematic", "dramatic", "triumphant"],
        bpm: None,
        energy: 0.4,
    },
];

/// Related genres used when the user picks a genre rather than a mood.
const RELATED: &[(&str, &[&str])] = &[
    ("jazz", &["bebop", "hard bop", "cool jazz", "modal", "fusion", "swing", "soul jazz", "vocal jazz"]),
    ("rock", &["alternative", "indie rock", "classic rock", "hard rock", "garage", "psychedelic", "progressive rock"]),
    ("electronic", &["electro", "techno", "house", "ambient", "idm", "downtempo", "trance", "drum and bass"]),
    ("classical", &["baroque", "romantic", "opera", "chamber", "symphony", "modern classical", "orchestral"]),
    ("hip hop", &["rap", "hip-hop", "trip hop", "boom bap"]),
    ("soul", &["r&b", "funk", "motown", "neo soul", "gospel"]),
    ("folk", &["singer-songwriter", "americana", "country", "acoustic", "bluegrass"]),
    ("metal", &["heavy metal", "doom", "black metal", "death metal", "thrash", "sludge"]),
    ("pop", &["synthpop", "indie pop", "dream pop", "electropop", "dance pop"]),
    ("blues", &["delta blues", "chicago blues", "electric blues", "rhythm and blues"]),
];

#[derive(Debug, Clone)]
pub struct Request {
    pub mood: Option<String>,
    pub genre: Option<String>,
    pub target_minutes: u32,
    pub max_per_artist: usize,
    /// 0 = ignore ratings, 1 = strongly prefer highly rated tracks.
    pub favour_rated: f32,
    /// 0 = ignore, 1 = strongly prefer tracks not played recently.
    pub freshness: f32,
}

impl Default for Request {
    fn default() -> Self {
        Request { mood: None, genre: None, target_minutes: 60, max_per_artist: 3, favour_rated: 0.5, freshness: 0.5 }
    }
}

pub fn find_mood(name: &str) -> Option<&'static Mood> {
    MOODS.iter().find(|m| m.name.eq_ignore_ascii_case(name))
}

fn genre_score(genre: &str, wanted: &str) -> f32 {
    let g = genre.to_lowercase();
    let w = wanted.to_lowercase();
    if g.is_empty() {
        return 0.0;
    }
    if g == w {
        return 1.0;
    }
    if g.contains(&w) || w.contains(&g) {
        return 0.85;
    }
    for (root, rel) in RELATED {
        let in_family = |x: &str| x.contains(root) || rel.iter().any(|r| x.contains(r));
        if in_family(&w) && in_family(&g) {
            return 0.55;
        }
    }
    0.0
}

/// Score in 0..∞ (0 = excluded).
pub fn score(t: &Track, req: &Request, now: i64) -> f32 {
    let mut s = 0.0f32;
    let mut relevant = false;
    if let Some(g) = &req.genre {
        let gs = genre_score(&t.genre, g);
        if gs == 0.0 {
            return 0.0;
        }
        s += gs * 2.0;
        relevant = true;
    }
    if let Some(m) = req.mood.as_deref().and_then(find_mood) {
        let g = t.genre.to_lowercase();
        let gs = m.genres.iter().filter(|(k, _)| g.contains(k)).map(|(_, w)| *w).fold(0.0, f32::max);
        let mood_tag = t.mood.to_lowercase();
        let ts = if m.tags.iter().any(|k| mood_tag.contains(k)) { 1.5 } else { 0.0 };
        let bs = match (m.bpm, t.bpm) {
            (Some((lo, hi)), Some(b)) if b >= lo && b <= hi => 0.6,
            (Some(_), Some(_)) => -0.6,
            _ => 0.0,
        };
        if gs + ts <= 0.0 {
            return 0.0;
        }
        s += gs * 1.5 + ts + bs;
        // Loudness: ReplayGain is negative for loud masters.
        if let Some(gain) = t.rg_track_gain {
            let loud = (-gain / 10.0).clamp(-1.0, 1.0);
            s += 0.4 * loud * m.energy;
        }
        relevant = true;
    }
    if !relevant {
        s = 1.0;
    }
    s += req.favour_rated * (t.rating as f32 / 5.0) * 1.2;
    if t.loved {
        s += req.favour_rated * 0.8;
    }
    if let Some(lp) = t.last_played {
        let days = ((now - lp) as f32 / 86_400.0).max(0.0);
        if days < 3.0 {
            s -= req.freshness * 1.2;
        } else if days < 14.0 {
            s -= req.freshness * 0.4;
        }
    }
    s.max(0.05)
}

/// Build the playlist. Returns track ids in play order.
pub fn generate(library: &[Track], req: &Request, rng: &mut impl Rng) -> Vec<TrackId> {
    let now = now_unix();
    let mut pool: Vec<(f32, &Track)> = library.iter().map(|t| (score(t, req, now), t)).filter(|(s, _)| *s > 0.0).collect();
    let target_ms = req.target_minutes as u64 * 60_000;
    let mut out = Vec::new();
    let mut total = 0u64;
    let mut per_artist: HashMap<String, usize> = HashMap::new();
    let mut albums: HashMap<String, usize> = HashMap::new();
    let mut last_artist = String::new();

    while total < target_ms && !pool.is_empty() {
        let sum: f32 = pool.iter().map(|(s, _)| s * s).sum();
        let mut r = rng.gen::<f32>() * sum;
        let mut pick = pool.len() - 1;
        for (i, (s, _)) in pool.iter().enumerate() {
            r -= s * s;
            if r <= 0.0 {
                pick = i;
                break;
            }
        }
        let (_, t) = pool.swap_remove(pick);
        let artist = t.display_artist().to_lowercase();
        let count = per_artist.entry(artist.clone()).or_default();
        if *count >= req.max_per_artist || (artist == last_artist && pool.len() > 10) {
            continue;
        }
        let al = albums.entry(t.album.to_lowercase()).or_default();
        if *al >= 2 && pool.len() > 10 {
            continue;
        }
        *count += 1;
        *al += 1;
        last_artist = artist;
        total += t.duration_ms;
        out.push(t.id);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    fn tr(id: i64, artist: &str, genre: &str) -> Track {
        Track {
            id,
            artist: artist.into(),
            album: format!("{artist} {id}"),
            genre: genre.into(),
            duration_ms: 240_000,
            ..Default::default()
        }
    }

    #[test]
    fn chill_prefers_ambient_and_spreads_artists() {
        let mut lib = Vec::new();
        for i in 0..40 {
            lib.push(tr(i, &format!("A{}", i % 8), if i % 2 == 0 { "Ambient" } else { "Death Metal" }));
        }
        let req = Request { mood: Some("Chill".into()), target_minutes: 40, ..Default::default() };
        let ids = generate(&lib, &req, &mut rand::rngs::StdRng::seed_from_u64(1));
        assert!(!ids.is_empty());
        for id in &ids {
            assert_eq!(lib[*id as usize].genre, "Ambient");
        }
        for w in ids.windows(2) {
            assert_ne!(lib[w[0] as usize].artist, lib[w[1] as usize].artist);
        }
    }

    #[test]
    fn genre_family_matching() {
        assert!(genre_score("Hard Bop", "Jazz") > 0.5);
        assert_eq!(genre_score("Techno", "Jazz"), 0.0);
    }
}
