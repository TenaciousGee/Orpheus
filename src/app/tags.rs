// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! The tag editor: change title, artist, album and the rest for one song or
//! many at once, and set or remove embedded cover art.

use super::*;
use crate::library::tags::{self, Cover, FIELDS};
use crate::TagField;

pub(super) struct TagEdit {
    tracks: Vec<Track>,
    original: Vec<String>,
    mixed: Vec<bool>,
    current: Vec<String>,
    edited: Vec<bool>,
    cover: CoverChoice,
    skipped_cue: usize,
}

enum CoverChoice {
    Keep,
    Remove,
    Set(Vec<u8>, String),
}

impl App {
    pub(super) fn open_tag_editor(&mut self, ids: &[TrackId]) {
        let all = self.lib.get_many(ids);
        // Songs inside a CUE sheet share one file: their tags live in the .cue.
        let (cue, mut files): (Vec<Track>, Vec<Track>) = all.into_iter().partition(|t| t.cue_index.is_some());
        let remote = files.iter().any(|t| crate::vfs::is_remote(&t.path));
        files.retain(|t| !crate::vfs::is_remote(&t.path) && t.path.exists());
        if remote && files.is_empty() {
            self.toast("Songs on media servers and network shares can't be edited from here");
            return;
        }
        let mut seen = std::collections::HashSet::new();
        files.retain(|t| seen.insert(t.path.clone()));
        if files.is_empty() {
            self.toast(if cue.is_empty() {
                "Those songs can't be found, so their tags can't be edited"
            } else {
                "Songs from a CUE sheet are named by the .cue file, so edit that instead"
            });
            return;
        }
        let values: Vec<Vec<String>> =
            files.iter().map(|t| tags::read_all(&t.path).unwrap_or_else(|_| vec![String::new(); FIELDS.len()])).collect();
        let n = FIELDS.len();
        let mut original = vec![String::new(); n];
        let mut mixed = vec![false; n];
        for f in 0..n {
            let first = &values[0][f];
            if values.iter().all(|v| &v[f] == first) {
                original[f] = first.clone();
            } else {
                mixed[f] = true;
            }
        }
        let count = files.len();
        self.ui.set_tags_title(ss(if count == 1 {
            format!("Edit tags \u{00B7} {}", files[0].path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default())
        } else {
            format!("Edit tags \u{00B7} {count} songs")
        }));
        let note = if count > 1 {
            "Fields that differ between the songs are left as they are unless you type something. Clearing a field that the songs share removes it from all of them."
        } else {
            "Clearing a field removes it from the file."
        };
        let note =
            if cue.is_empty() { note.to_string() } else { format!("{note} {} song(s) from CUE sheets are not included.", cue.len()) };
        self.ui.set_tags_note(ss(note));
        self.ui.set_tags_save_label(ss(if count == 1 { "Save".to_string() } else { format!("Save {count} songs") }));
        self.tag_edit = Some(TagEdit {
            tracks: files,
            current: original.clone(),
            original,
            mixed,
            edited: vec![false; n],
            cover: CoverChoice::Keep,
            skipped_cue: cue.len(),
        });
        self.push_tag_fields();
        self.push_tag_cover();
        self.ui.set_show_tags(true);
    }

    fn push_tag_fields(&self) {
        let Some(e) = &self.tag_edit else { return };
        let v: Vec<TagField> = FIELDS
            .iter()
            .enumerate()
            .map(|(i, (_, label))| TagField { label: ss(*label), text: ss(&e.current[i]), mixed: e.mixed[i] && !e.edited[i] })
            .collect();
        self.ui.set_tags_fields(ModelRc::from(Rc::new(VecModel::from(v))));
    }

    fn push_tag_cover(&self) {
        let Some(e) = &self.tag_edit else { return };
        let ui = &self.ui;
        ui.set_tags_cover_state(ss(match &e.cover {
            CoverChoice::Keep => String::new(),
            CoverChoice::Remove => "The cover will be removed when you save".to_string(),
            CoverChoice::Set(_, name) => format!("New cover: {name}"),
        }));
        let img = match &e.cover {
            CoverChoice::Set(bytes, _) => crate::online::artwork::decode_rgba(bytes, 400),
            CoverChoice::Remove => None,
            CoverChoice::Keep => crate::online::artwork::local(&e.tracks[0]).and_then(|b| crate::online::artwork::decode_rgba(&b, 400)),
        };
        match img {
            Some((w, h, px)) => {
                ui.set_tags_cover(rgba_image(w, h, &px));
                ui.set_tags_has_cover(true);
            }
            None => {
                ui.set_tags_has_cover(false);
                ui.set_tags_cover_note(ss(if matches!(e.cover, CoverChoice::Remove) { "No cover" } else { "No cover art" }));
            }
        }
    }

    pub(super) fn tags_edited(&mut self, i: i32, text: &str) {
        if let Some(e) = self.tag_edit.as_mut() {
            let i = i.max(0) as usize;
            if i < e.current.len() {
                e.current[i] = text.to_string();
                e.edited[i] = true;
            }
        }
    }

    pub(super) fn tags_action(&mut self, act: &str) {
        match act {
            "cover-set" => {
                let Some(p) =
                    rfd::FileDialog::new().set_title("Choose cover art").add_filter("Images", &["jpg", "jpeg", "png"]).pick_file()
                else {
                    return;
                };
                match std::fs::read(&p) {
                    Ok(b) if crate::online::artwork::decode_rgba(&b, 64).is_some() => {
                        let name = p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                        if let Some(e) = self.tag_edit.as_mut() {
                            e.cover = CoverChoice::Set(b, name);
                        }
                        self.push_tag_cover();
                    }
                    _ => self.toast("That image couldn't be read"),
                }
            }
            "cover-remove" => {
                if let Some(e) = self.tag_edit.as_mut() {
                    e.cover = CoverChoice::Remove;
                }
                self.push_tag_cover();
            }
            "save" => self.save_tags(),
            _ => {}
        }
    }

    fn save_tags(&mut self) {
        let Some(e) = self.tag_edit.take() else { return };
        // Only what was really changed: typed into, and different (or replacing mixed values).
        let changes: Vec<(String, String)> = FIELDS
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                e.edited[*i] && (e.current[*i].trim() != e.original[*i].trim() || (e.mixed[*i] && !e.current[*i].trim().is_empty()))
            })
            .map(|(i, (k, _))| (k.to_string(), e.current[i].clone()))
            .collect();
        let cover = match e.cover {
            CoverChoice::Keep => Cover::Keep,
            CoverChoice::Remove => Cover::Remove,
            CoverChoice::Set(b, _) => Cover::Set(b),
        };
        self.ui.set_show_tags(false);
        if changes.is_empty() && matches!(cover, Cover::Keep) {
            self.toast("Nothing was changed");
            return;
        }
        let tracks = e.tracks;
        let _ = e.skipped_cue;
        let tx = self.bg_tx.clone();
        self.status(&format!("Saving tags for {} song{}\u{2026}", tracks.len(), if tracks.len() == 1 { "" } else { "s" }));
        std::thread::spawn(move || {
            let mut updated = Vec::new();
            let mut errors = Vec::new();
            for t in &tracks {
                match tags::write(&t.path, &changes, &cover) {
                    Ok(()) => match crate::library::scan::read_file(&t.path, std::path::Path::new(&t.root)) {
                        Ok(nt) => updated.push(nt),
                        Err(e) => errors.push(format!("{}: {e}", t.path.display())),
                    },
                    Err(e) => {
                        errors.push(format!("{}: {e}", t.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()))
                    }
                }
            }
            let _ = tx.send(Bg::TagsSaved(updated, errors));
        });
    }

    pub(super) fn on_tags_saved(&mut self, updated: Vec<Track>, errors: Vec<String>) {
        for t in &updated {
            if let Err(e) = self.lib.upsert(t) {
                log::warn!("tags: {e:#}");
            }
        }
        let n = updated.len();
        match errors.first() {
            None => {
                let m = format!("Saved tags for {n} song{}", if n == 1 { "" } else { "s" });
                self.status(&m);
                self.toast(&m);
            }
            Some(first) => self.toast(&format!("Saved {n}; {} couldn't be written ({first})", errors.len())),
        }
        self.reload_library_tree();
        self.refresh_playlist_tree();
        self.refresh_main();
        if let Some(id) = self.now.as_ref().map(|t| t.id) {
            if updated.iter().any(|t| self.now.as_ref().map(|n| n.path == t.path).unwrap_or(false)) {
                self.set_now(id);
            }
        }
    }
}
