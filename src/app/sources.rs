// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Settings > Network: media servers (DLNA/UPnP) and SMB shares as library
//! sources. Reading them happens with the library scan (see `start_scan`).

use super::*;
use crate::config::NetSource;
use crate::online::dlna::{self, MediaServerInfo};
use crate::vfs::smb;
use crate::NetRow;

/// `smb://server/share/folder` from what people type: `\\server\share\folder`,
/// `//server/share`, `server/share`, or a full smb:// URL.
pub fn normalise_share(input: &str) -> Option<String> {
    let s = input.trim().replace('\\', "/");
    let s = s.trim_end_matches('/');
    let rest = s.strip_prefix("smb://").or_else(|| s.strip_prefix("cifs://")).or_else(|| s.strip_prefix("//")).unwrap_or(s);
    let rest = rest.trim_start_matches('/');
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let server = parts.next()?;
    let share = parts.next()?;
    let tail: Vec<&str> = parts.collect();
    let mut out = format!("smb://{server}/{share}");
    if !tail.is_empty() {
        out.push('/');
        out.push_str(&tail.join("/"));
    }
    Some(out)
}

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

impl App {
    /// Make the sources' badges and share sign-ins known to the rest of the app.
    pub(super) fn init_sources(&self) {
        crate::library::sources::set(&self.settings.network_sources);
        for s in self.settings.network_sources.iter().filter(|s| s.is_share()) {
            smb::set_credentials(&s.root, &s.user, &crate::config::password(&s.root), &s.workgroup);
        }
    }

    fn status_detail(&self, root: &str, fallback: &str) -> (String, bool) {
        match self.source_status.get(root) {
            Some(Ok(n)) => (format!("In your library \u{00B7} {}", plural(*n, "song")), false),
            Some(Err(e)) => (e.clone(), true),
            None if self.busy => ("Reading\u{2026}".into(), false),
            None => (fallback.to_string(), false),
        }
    }

    pub(super) fn push_net(&mut self) {
        self.ui.set_badges_library(self.settings.badges_library);
        self.ui.set_badges_queue(self.settings.badges_queue);
        let mut servers: Vec<NetRow> = Vec::new();
        for s in self.settings.network_sources.iter().filter(|s| !s.is_share()) {
            let (detail, problem) = self.status_detail(&s.root, "Will be read at the next library scan");
            servers.push(NetRow { root: ss(&s.root), name: ss(&s.name), detail: ss(detail), label: ss(&s.label), added: true, problem });
        }
        for m in &self.media_servers {
            if self.settings.network_sources.iter().any(|s| s.root == m.root()) {
                continue;
            }
            let host = url::Url::parse(&m.location).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
            let what =
                if m.model.is_empty() || m.model.starts_with("Windows Media") { "Media server".to_string() } else { m.model.clone() };
            servers.push(NetRow {
                root: ss(m.root()),
                name: ss(&m.name),
                detail: ss(format!("{what} at {host}")),
                label: ss(m.default_label()),
                added: false,
                problem: false,
            });
        }
        let shares: Vec<NetRow> = self
            .settings
            .network_sources
            .iter()
            .filter(|s| s.is_share())
            .map(|s| {
                let (detail, problem) = self.status_detail(&s.root, "Will be read at the next library scan");
                let who = if s.user.is_empty() { "guest".to_string() } else { s.user.clone() };
                NetRow {
                    root: ss(&s.root),
                    name: ss(&s.root),
                    detail: ss(format!("{detail} \u{00B7} signed in as {who}")),
                    label: ss(&s.label),
                    added: true,
                    problem,
                }
            })
            .collect();
        self.ui.set_net_servers(ModelRc::from(Rc::new(VecModel::from(servers))));
        self.ui.set_net_shares(ModelRc::from(Rc::new(VecModel::from(shares))));
        self.ui.set_smb_note(ss(match smb::available() {
            Ok(()) => String::new(),
            Err(e) => format!("Network shares need {e}"),
        }));
    }

    pub(super) fn discover_media_servers(&mut self) {
        if self.ui.get_net_searching() {
            return;
        }
        self.net_searched = Some(Instant::now());
        self.ui.set_net_searching(true);
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Bg::MediaServers(dlna::discover(Duration::from_millis(2500))));
        });
    }

    /// Settings opened: look around if we haven't lately.
    pub(super) fn open_network_settings(&mut self) {
        self.push_net();
        if self.net_searched.is_none_or(|t| t.elapsed() > Duration::from_secs(300)) {
            self.discover_media_servers();
        }
    }

    pub(super) fn on_media_servers(&mut self, found: Vec<MediaServerInfo>) {
        self.ui.set_net_searching(false);
        // Keep servers added by address that SSDP didn't see.
        for m in std::mem::take(&mut self.media_servers) {
            if !found.iter().any(|f| f.udn == m.udn) {
                self.media_servers.push(m);
            }
        }
        let n = found.len();
        self.media_servers.extend(found);
        self.ui.set_net_status(ss(match n {
            0 => "No media servers answered. If yours is on another subnet or behind a firewall, add it by address.".to_string(),
            n => format!("Found {}.", plural(n, "media server")),
        }));
        self.push_net();
    }

    fn add_server(&mut self, m: MediaServerInfo) {
        let root = m.root();
        if !self.settings.network_sources.iter().any(|s| s.root == root) {
            self.settings.network_sources.push(NetSource {
                root: root.clone(),
                label: m.default_label(),
                name: m.name.clone(),
                location: m.location.clone(),
                ..Default::default()
            });
        }
        if !self.media_servers.iter().any(|o| o.udn == m.udn) {
            self.media_servers.push(m.clone());
        }
        self.source_status.remove(&root);
        self.init_sources();
        self.settings.save();
        self.ui.set_net_status(ss(format!("Adding {}: its music will appear in the library shortly.", m.name)));
        self.push_net();
        self.sync_sources_now();
    }

    /// Read the network sources (and folders) now, showing progress.
    fn sync_sources_now(&mut self) {
        if self.busy {
            self.sync_again = true;
            return;
        }
        self.scan_quiet = false;
        self.start_scan();
        self.push_net();
    }

    pub(super) fn net_action(&mut self, act: &str, root: &str) {
        match act {
            "search" => self.discover_media_servers(),
            "sync" => self.sync_sources_now(),
            "add" => {
                if let Some(m) = self.media_servers.iter().find(|m| m.root() == root).cloned() {
                    self.add_server(m);
                }
            }
            "remove" => {
                let Some(i) = self.settings.network_sources.iter().position(|s| s.root == root) else { return };
                let s = self.settings.network_sources.remove(i);
                if s.is_share() {
                    crate::config::set_password(&s.root, "");
                } else if !self.media_servers.iter().any(|m| m.root() == s.root) {
                    // Keep it listed, so it can be added back with one click.
                    self.media_servers.push(MediaServerInfo {
                        udn: s.root.trim_start_matches("dlna://").to_string(),
                        name: s.name.clone(),
                        location: s.location.clone(),
                        ..Default::default()
                    });
                }
                // Hidden rather than deleted: adding it again brings back ratings and playlists.
                dlna::mark_offline(&self.lib, root);
                self.source_status.remove(root);
                self.init_sources();
                self.settings.save();
                self.push_net();
                self.reload_library_tree();
                self.refresh_main();
                self.refresh_library_text();
                self.toast(&format!("Removed {} from the library", if s.name.is_empty() { &s.root } else { &s.name }));
            }
            _ => {}
        }
    }

    /// The badge switches on the Network page: they apply straight away.
    pub(super) fn badges_changed(&mut self) {
        self.settings.badges_library = self.ui.get_badges_library();
        self.settings.badges_queue = self.ui.get_badges_queue();
        self.settings.save();
        self.flatten_library();
        self.refresh_main();
    }

    pub(super) fn net_label(&mut self, root: &str, label: &str) {
        let Some(s) = self.settings.network_sources.iter_mut().find(|s| s.root == root) else { return };
        s.label = label.trim().chars().take(20).collect();
        if s.label.is_empty() {
            s.label = if s.is_share() {
                smb::server_share(&s.root).map(|x| x.0).unwrap_or_default()
            } else {
                self.media_servers.iter().find(|m| m.root() == root).map(|m| m.default_label()).unwrap_or_else(|| "DLNA".into())
            };
        }
        self.init_sources();
        self.settings.save();
        // Badges are looked up when rows are drawn: no need to re-read the library.
        self.flatten_library();
        self.refresh_main();
    }

    pub(super) fn net_add_address(&mut self, addr: &str) {
        let addr = addr.trim().to_string();
        if addr.is_empty() {
            return;
        }
        self.ui.set_net_status(ss(format!("Looking for a media server at {addr}\u{2026}")));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Bg::ServerProbed(dlna::probe(&addr).map_err(|e| format!("No media server found at {addr}: {e:#}"))));
        });
    }

    pub(super) fn on_server_probed(&mut self, r: Result<MediaServerInfo, String>) {
        match r {
            Ok(m) => {
                self.ui.set_net_address(ss(""));
                self.add_server(m);
            }
            Err(e) => self.ui.set_net_status(ss(e)),
        }
    }

    pub(super) fn share_connect(&mut self) {
        let Some(root) = normalise_share(&self.ui.get_share_url()) else {
            self.ui.set_share_status(ss("Enter the share as smb://server/share (a folder inside it is fine too)."));
            return;
        };
        if self.settings.network_sources.iter().any(|s| s.root == root) {
            self.ui.set_share_status(ss("That share is already in your library."));
            return;
        }
        if let Err(e) = smb::available() {
            self.ui.set_share_status(ss(format!("Network shares need {e}")));
            return;
        }
        let server = smb::server_share(&root).map(|x| x.0).unwrap_or_default();
        let label = self.ui.get_share_label().trim().to_string();
        let src = NetSource {
            root: root.clone(),
            label: if label.is_empty() { server.clone() } else { label },
            name: root.clone(),
            user: self.ui.get_share_user().trim().to_string(),
            workgroup: self.ui.get_share_group().trim().to_string(),
            ..Default::default()
        };
        let pw = self.ui.get_share_pass().to_string();
        self.ui.set_share_checking(true);
        self.ui.set_share_status(ss(format!("Connecting to {server}\u{2026}")));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            smb::set_credentials(&src.root, &src.user, &pw, &src.workgroup);
            let r =
                crate::vfs::list_dir(std::path::Path::new(&src.root)).map(|v| v.len()).map_err(|e| format!("Couldn't open the share: {e}"));
            let _ = tx.send(Bg::ShareChecked(r.map(|n| (src, pw, n))));
        });
    }

    pub(super) fn on_share_checked(&mut self, r: Result<(NetSource, String, usize), String>) {
        self.ui.set_share_checking(false);
        match r {
            Ok((src, pw, _)) => {
                crate::config::set_password(&src.root, &pw);
                let name = src.root.clone();
                self.settings.network_sources.push(src);
                self.init_sources();
                self.settings.save();
                for (f, v) in [("url", ""), ("user", ""), ("pass", ""), ("group", ""), ("label", "")] {
                    let v = ss(v);
                    match f {
                        "url" => self.ui.set_share_url(v),
                        "user" => self.ui.set_share_user(v),
                        "pass" => self.ui.set_share_pass(v),
                        "group" => self.ui.set_share_group(v),
                        _ => self.ui.set_share_label(v),
                    }
                }
                self.ui.set_share_form(false);
                self.ui.set_share_status(ss(""));
                self.ui.set_net_status(ss(format!("Connected to {name}: reading its music now.")));
                self.push_net();
                self.sync_sources_now();
            }
            Err(e) => self.ui.set_share_status(ss(e)),
        }
    }

    pub(super) fn on_source_status(&mut self, root: String, r: Result<usize, String>, location: Option<String>) {
        if let Some(loc) = location {
            if let Some(s) = self.settings.network_sources.iter_mut().find(|s| s.root == root) {
                if s.location != loc {
                    s.location = loc;
                    self.settings.save();
                }
            }
        }
        self.source_status.insert(root, r);
        self.push_net();
    }
}

#[cfg(test)]
mod tests {
    use super::normalise_share;

    #[test]
    fn share_addresses_people_type() {
        assert_eq!(normalise_share(r"\\nas\music\Albums").as_deref(), Some("smb://nas/music/Albums"));
        assert_eq!(normalise_share("smb://nas/music/").as_deref(), Some("smb://nas/music"));
        assert_eq!(normalise_share("//192.168.1.5/Media").as_deref(), Some("smb://192.168.1.5/Media"));
        assert_eq!(normalise_share("nas/music").as_deref(), Some("smb://nas/music"));
        assert_eq!(normalise_share("nas"), None);
    }
}
