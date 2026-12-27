// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Which network source a library root belongs to, for the badge shown
//! beside albums that aren't stored locally.

use crate::config::NetSource;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::OnceLock;

fn labels() -> &'static RwLock<HashMap<String, String>> {
    static L: OnceLock<RwLock<HashMap<String, String>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// Update the badge labels shown for network sources.
pub fn set(sources: &[NetSource]) {
    *labels().write() = sources.iter().map(|s| (s.root.clone(), s.label.clone())).collect();
}

/// The badge for a track's root: `None` for local music.
pub fn badge(root: &str) -> Option<String> {
    if !root.contains("://") {
        return None;
    }
    if let Some(l) = labels().read().get(root).filter(|l| !l.is_empty()) {
        return Some(l.clone());
    }
    // A source that has been removed but whose songs are still cached.
    Some(if root.starts_with("smb://") {
        crate::vfs::smb::server_share(root).map(|x| x.0).unwrap_or_else(|| "SMB".into())
    } else if root.starts_with(crate::online::jellyfin::ROOT_SCHEME) {
        crate::online::jellyfin::BADGE.into()
    } else {
        crate::online::dlna::GENERIC_BADGE.into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_music_has_no_badge() {
        set(&[NetSource { root: "dlna://abc".into(), label: "Plex".into(), ..Default::default() }]);
        assert_eq!(badge("/home/me/Music"), None);
        assert_eq!(badge("dlna://abc").as_deref(), Some("Plex"));
        assert_eq!(badge("smb://diskstation/music").as_deref(), Some("diskstation"));
        assert_eq!(badge("jellyfin://removed-server").as_deref(), Some("Jellyfin"));
    }
}
