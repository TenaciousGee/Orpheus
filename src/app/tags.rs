// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! The tag editor: change title, artist, album and the rest for one song or
//! many at once, and set or remove embedded cover art.

use super::copy;
use super::keys;
use super::*;
use crate::library::tags::{self, Cover, FIELDS};
use crate::TagField;

/// The tag editor's cover preview is decoded at most this size (pixels).
const COVER_PREVIEW_PX: u32 = 400;
/// Image types that can be embedded as cover art.
const COVER_IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png"];

pub(super) struct TagEdit {
    tracks: Vec<Track>,
    original: Vec<String>,
    mixed: Vec<bool>,
    current: Vec<String>,
    edited: Vec<bool>,
    cover: CoverChoice,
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
            self.toast(copy::REMOTE_TAGS_READ_ONLY);
            return;
        }
        let mut seen = std::collections::HashSet::new();
        files.retain(|t| seen.insert(t.path.clone()));
        if files.is_empty() {
            self.toast(if cue.is_empty() { copy::MISSING_TAGS_READ_ONLY } else { copy::CUE_TAGS_READ_ONLY });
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
        self.tag_edit =
            Some(TagEdit { tracks: files, current: original.clone(), original, mixed, edited: vec![false; n], cover: CoverChoice::Keep });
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
            CoverChoice::Remove => copy::COVER_WILL_BE_REMOVED.to_string(),
            CoverChoice::Set(_, name) => copy::new_cover(name),
        }));
        let img = match &e.cover {
            CoverChoice::Set(bytes, _) => crate::online::artwork::decode_rgba(bytes, COVER_PREVIEW_PX),
            CoverChoice::Remove => None,
            CoverChoice::Keep => {
                crate::online::artwork::local(&e.tracks[0]).and_then(|b| crate::online::artwork::decode_rgba(&b, COVER_PREVIEW_PX))
            }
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
            keys::tag_editor::COVER_SET => {
                let Some(p) = rfd::FileDialog::new()
                    .set_title(copy::DIALOG_CHOOSE_COVER)
                    .add_filter(copy::FILTER_IMAGES, COVER_IMAGE_EXTENSIONS)
                    .pick_file()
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
                    _ => self.toast(copy::IMAGE_UNREADABLE),
                }
            }
            keys::tag_editor::COVER_REMOVE => {
                if let Some(e) = self.tag_edit.as_mut() {
                    e.cover = CoverChoice::Remove;
                }
                self.push_tag_cover();
            }
            keys::tag_editor::SAVE => self.save_tags(),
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
            self.toast(copy::NOTHING_CHANGED);
            return;
        }
        let tracks = e.tracks;
        let tx = self.bg_tx.clone();
        self.status(&copy::saving_tags(tracks.len()));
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
            crate::util::send_or_drop(&tx, Bg::TagsSaved(updated, errors));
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
                let m = copy::tags_saved(n);
                self.status(&m);
                self.toast(&m);
            }
            Some(first) => self.toast(&copy::tags_partly_saved(n, errors.len(), first)),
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
