// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Settings > Network: media servers (DLNA/UPnP and Jellyfin) and SMB shares
//! as library sources. Reading them happens with the library scan (see
//! `start_scan`).

use super::keys;

/// How long to wait for media servers to answer a search.
const MEDIA_SERVER_SEARCH_MS: u64 = 2_500;
/// Opening the Network page searches again if the last search is older.
const MEDIA_SERVER_RESEARCH_SECS: u64 = 300;
/// The badge label a user can give a share or server.
const MAX_SOURCE_LABEL_CHARS: usize = 20;
use super::copy;
use super::*;
use crate::config::NetSource;
use crate::online::dlna::{self, MediaServerInfo};
use crate::online::jellyfin;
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

impl App {
    /// Make the sources' badges and share sign-ins known to the rest of the
    /// app. Passwords come from the keyring, which may need unlocking, so
    /// they're loaded on a worker thread (which also reports where they're kept).
    pub(super) fn init_sources(&self) {
        crate::library::sources::set(&self.settings.network_sources);
        let sign_ins = sign_in_sources(&self.settings.network_sources);
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            load_sign_ins(&sign_ins);
            crate::util::send_or_drop(&tx, Bg::PasswordStore(crate::credentials::store_in_use()));
        });
    }

    fn status_detail(&self, root: &str, fallback: &str) -> (String, bool) {
        match self.source_status.get(root) {
            Some(Ok(n)) => (copy::songs_in_library(*n), false),
            Some(Err(e)) => (e.clone(), true),
            None if self.busy => (copy::READING.into(), false),
            None => (fallback.to_string(), false),
        }
    }

    pub(super) fn push_net(&mut self) {
        self.ui.set_badges_library(self.settings.badges_library);
        self.ui.set_badges_queue(self.settings.badges_queue);
        let mut servers: Vec<NetRow> = Vec::new();
        for s in self.settings.network_sources.iter().filter(|s| !s.is_share()) {
            let (mut detail, problem) = self.status_detail(&s.root, copy::READ_AT_NEXT_SCAN);
            let signed_out = s.is_jellyfin() && detail == copy::JELLYFIN_SIGNED_OUT;
            if s.is_jellyfin() && !signed_out {
                detail = copy::signed_in_as(&detail, &s.user);
            }
            servers.push(NetRow {
                root: ss(&s.root),
                name: ss(&s.name),
                detail: ss(detail),
                label: ss(&s.label),
                added: true,
                problem,
                sign_in: signed_out,
            });
        }
        // Jellyfin servers not added yet: signing in adds them.
        for j in &self.jellyfin_servers {
            if self.settings.network_sources.iter().any(|s| s.root == j.root()) {
                continue;
            }
            servers.push(NetRow {
                root: ss(j.root()),
                name: ss(&j.name),
                detail: ss(copy::jellyfin_at(&j.version, &j.host())),
                label: ss(jellyfin::BADGE),
                added: false,
                problem: false,
                sign_in: true,
            });
        }
        // Hosts with a Jellyfin server known natively: its DLNA plugin (if
        // installed) would list the same music twice, so it isn't offered.
        let jellyfin_hosts: Vec<String> = self
            .jellyfin_servers
            .iter()
            .map(|j| j.host())
            .chain(self.settings.network_sources.iter().filter(|s| s.is_jellyfin()).filter_map(|s| host_of(&s.location)))
            .collect();
        for m in &self.media_servers {
            if self.settings.network_sources.iter().any(|s| s.root == m.root()) {
                continue;
            }
            if m.default_label() == jellyfin::BADGE && host_of(&m.location).is_some_and(|h| jellyfin_hosts.contains(&h)) {
                continue;
            }
            let host = url::Url::parse(&m.location).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
            let what = if m.model.is_empty() || m.model.starts_with("Windows Media") {
                copy::GENERIC_MEDIA_SERVER.to_string()
            } else {
                m.model.clone()
            };
            servers.push(NetRow {
                root: ss(m.root()),
                name: ss(&m.name),
                detail: ss(copy::media_server_at(&what, &host)),
                label: ss(m.default_label()),
                added: false,
                problem: false,
                sign_in: false,
            });
        }
        let shares: Vec<NetRow> = self
            .settings
            .network_sources
            .iter()
            .filter(|s| s.is_share())
            .map(|s| {
                let (detail, problem) = self.status_detail(&s.root, copy::READ_AT_NEXT_SCAN);
                let who = if s.user.is_empty() { copy::GUEST_USER.to_string() } else { s.user.clone() };
                NetRow {
                    root: ss(&s.root),
                    name: ss(&s.root),
                    detail: ss(copy::signed_in_as(&detail, &who)),
                    label: ss(&s.label),
                    added: true,
                    problem,
                    sign_in: false,
                }
            })
            .collect();
        self.ui.set_net_servers(ModelRc::from(Rc::new(VecModel::from(servers))));
        self.ui.set_net_shares(ModelRc::from(Rc::new(VecModel::from(shares))));
        self.ui.set_smb_note(ss(match smb::available() {
            Ok(()) => String::new(),
            Err(e) => copy::shares_need(e),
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
            let wait = Duration::from_millis(MEDIA_SERVER_SEARCH_MS);
            let jf = std::thread::spawn(move || jellyfin::discover(wait));
            let found = dlna::discover(wait);
            let jellyfin_found = jf.join().unwrap_or_else(|_| {
                log::error!("Jellyfin discovery stopped unexpectedly");
                Vec::new()
            });
            crate::util::send_or_drop(&tx, Bg::MediaServers(found, jellyfin_found));
        });
    }

    /// Settings opened: look around if we haven't lately.
    pub(super) fn open_network_settings(&mut self) {
        self.push_net();
        if self.net_searched.is_none_or(|t| t.elapsed() > Duration::from_secs(MEDIA_SERVER_RESEARCH_SECS)) {
            self.discover_media_servers();
        }
    }

    pub(super) fn on_media_servers(&mut self, found: Vec<MediaServerInfo>, jellyfin_found: Vec<jellyfin::ServerInfo>) {
        self.ui.set_net_searching(false);
        // Keep servers added by address that SSDP didn't see.
        for m in std::mem::take(&mut self.media_servers) {
            if !found.iter().any(|f| f.udn == m.udn) {
                self.media_servers.push(m);
            }
        }
        for j in std::mem::take(&mut self.jellyfin_servers) {
            if !jellyfin_found.iter().any(|f| f.id == j.id) {
                self.jellyfin_servers.push(j);
            }
        }
        let n = found.len() + jellyfin_found.len();
        self.media_servers.extend(found);
        self.jellyfin_servers.extend(jellyfin_found);
        self.ui.set_net_status(ss(copy::media_servers_found(n)));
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
        self.ui.set_net_status(ss(copy::adding_server(&m.name)));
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
            keys::network::SEARCH => self.discover_media_servers(),
            keys::network::SYNC => self.sync_sources_now(),
            keys::network::ADD => {
                if let Some(m) = self.media_servers.iter().find(|m| m.root() == root).cloned() {
                    self.add_server(m);
                }
            }
            keys::network::SIGN_IN => self.open_jellyfin_form(root),
            keys::network::REMOVE => {
                let Some(i) = self.settings.network_sources.iter().position(|s| s.root == root) else { return };
                let s = self.settings.network_sources.remove(i);
                if s.is_share() {
                    let root = s.root.clone();
                    std::thread::spawn(move || crate::credentials::forget(&root));
                } else if s.is_jellyfin() {
                    let (root, address) = (s.root.clone(), s.location.clone());
                    std::thread::spawn(move || {
                        if let Some(token) = crate::credentials::password(&root) {
                            jellyfin::sign_out(&address, &token);
                        }
                        jellyfin::forget_session(jellyfin::id_of(&root));
                        crate::credentials::forget(&root);
                    });
                    // Keep it listed, so it can be signed in to again.
                    if !self.jellyfin_servers.iter().any(|j| j.root() == s.root) {
                        self.jellyfin_servers.push(jellyfin::ServerInfo {
                            id: jellyfin::id_of(&s.root).to_string(),
                            name: s.name.clone(),
                            address: s.location.clone(),
                            version: String::new(),
                        });
                    }
                } else if !self.media_servers.iter().any(|m| m.root() == s.root) {
                    // Keep it listed, so it can be added back with one click.
                    self.media_servers.push(MediaServerInfo {
                        udn: dlna::udn_of(&s.root).to_string(),
                        name: s.name.clone(),
                        location: s.location.clone(),
                        ..Default::default()
                    });
                }
                // Hidden rather than deleted: adding it again brings back ratings and playlists.
                crate::util::log_failure("mark offline", dlna::mark_offline(&self.lib, root));
                self.source_status.remove(root);
                self.init_sources();
                self.settings.save();
                self.push_net();
                self.reload_library_tree();
                self.refresh_main();
                self.refresh_library_text();
                self.toast(&copy::removed_source(if s.name.is_empty() { &s.root } else { &s.name }));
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
        s.label = label.trim().chars().take(MAX_SOURCE_LABEL_CHARS).collect();
        if s.label.is_empty() {
            s.label = if s.is_share() {
                smb::server_share(&s.root).map(|x| x.0).unwrap_or_default()
            } else if s.is_jellyfin() {
                jellyfin::BADGE.to_string()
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
        self.ui.set_net_status(ss(copy::looking_for_server(&addr)));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            // A Jellyfin server is read through its own API, after signing in.
            if let Ok(s) = jellyfin::probe(&addr) {
                crate::util::send_or_drop(&tx, Bg::JellyfinFound(s));
                return;
            }
            crate::util::send_or_drop(&tx, Bg::ServerProbed(dlna::probe(&addr).map_err(|e| copy::no_server_at(&addr, format!("{e:#}")))));
        });
    }

    /// Open the Jellyfin sign-in form for a server listed under `root`
    /// (found on the network, or added before and now signed out).
    fn open_jellyfin_form(&mut self, root: &str) {
        let known =
            self.settings.network_sources.iter().find(|s| s.root == root).map(|s| (s.location.clone(), s.user.clone(), s.name.clone()));
        let found = self.jellyfin_servers.iter().find(|j| j.root() == root).map(|j| (j.address.clone(), String::new(), j.name.clone()));
        let Some((address, user, name)) = known.or(found) else { return };
        self.ui.set_jf_address(ss(address));
        self.ui.set_jf_user(ss(user));
        self.ui.set_jf_pass(ss(""));
        self.ui.set_jf_status(ss(copy::sign_in_to(&name)));
        self.ui.set_jf_form(true);
    }

    /// A Jellyfin server found at a typed address: ask for a sign-in.
    pub(super) fn on_jellyfin_found(&mut self, s: jellyfin::ServerInfo) {
        self.ui.set_net_address(ss(""));
        self.ui.set_net_status(ss(""));
        if !self.jellyfin_servers.iter().any(|j| j.id == s.id) {
            self.jellyfin_servers.push(s.clone());
        }
        self.push_net();
        self.open_jellyfin_form(&s.root());
    }

    /// The sign-in form's button: check the address and sign in, off the UI thread.
    pub(super) fn jellyfin_sign_in(&mut self) {
        let address = self.ui.get_jf_address().trim().to_string();
        let user = self.ui.get_jf_user().trim().to_string();
        let password = self.ui.get_jf_pass().to_string();
        if address.is_empty() || user.is_empty() {
            self.ui.set_jf_status(ss(copy::JELLYFIN_FORM_HELP));
            return;
        }
        self.ui.set_jf_checking(true);
        self.ui.set_jf_status(ss(copy::SIGNING_IN));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let r = jellyfin::probe(&address)
                .and_then(|server| jellyfin::sign_in(&server.address, &user, &password).map(|token| (server, user, token)))
                .map_err(|e| copy::jellyfin_sign_in_failed(format!("{e:#}")));
            crate::util::send_or_drop(&tx, Bg::JellyfinSignedIn(r));
        });
    }

    pub(super) fn on_jellyfin_signed_in(&mut self, r: Result<(jellyfin::ServerInfo, String, String), String>) {
        self.ui.set_jf_checking(false);
        let (server, user, token) = match r {
            Ok(x) => x,
            Err(e) => {
                self.ui.set_jf_status(ss(e));
                return;
            }
        };
        let root = server.root();
        jellyfin::set_session(&server.id, &server.address, &token);
        self.save_secret(&root, token);
        match self.settings.network_sources.iter_mut().find(|s| s.root == root) {
            // Signing in again: keep its badge, update the rest.
            Some(s) => {
                s.location = server.address.clone();
                s.user = user;
                s.name = server.name.clone();
            }
            None => self.settings.network_sources.push(NetSource {
                root: root.clone(),
                label: jellyfin::BADGE.into(),
                name: server.name.clone(),
                location: server.address.clone(),
                user,
                ..Default::default()
            }),
        }
        if !self.jellyfin_servers.iter().any(|j| j.id == server.id) {
            self.jellyfin_servers.push(server.clone());
        }
        self.source_status.remove(&root);
        self.init_sources();
        self.settings.save();
        self.ui.set_jf_pass(ss(""));
        self.ui.set_jf_form(false);
        self.ui.set_jf_status(ss(""));
        self.ui.set_net_status(ss(copy::adding_server(&server.name)));
        self.push_net();
        self.sync_sources_now();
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
            self.ui.set_share_status(ss(copy::SHARE_ADDRESS_HELP));
            return;
        };
        if self.settings.network_sources.iter().any(|s| s.root == root) {
            self.ui.set_share_status(ss(copy::SHARE_ALREADY_ADDED));
            return;
        }
        if let Err(e) = smb::available() {
            self.ui.set_share_status(ss(copy::shares_need(e)));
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
        self.ui.set_share_status(ss(copy::connecting_to(&server)));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            smb::set_credentials(&src.root, &src.user, &pw, &src.workgroup);
            let r = crate::vfs::list_dir(std::path::Path::new(&src.root)).map(|v| v.len()).map_err(copy::share_unreadable);
            crate::util::send_or_drop(&tx, Bg::ShareChecked(r.map(|n| (src, pw, n))));
        });
    }

    /// Keep a share's password or Jellyfin's access token: usable at once,
    /// stored (keyring or file) in the background. The user hears about it
    /// only if the keyring is there but refused, or if it couldn't be saved.
    fn save_secret(&self, root: &str, pw: String) {
        crate::credentials::remember(root, &pw);
        let (root, tx) = (root.to_string(), self.bg_tx.clone());
        std::thread::spawn(move || {
            use crate::credentials::Saved;
            match crate::credentials::save(&root, &pw) {
                Ok(Saved::InKeyring | Saved::InFile | Saved::NotNeeded) => {}
                Ok(Saved::InFileInstead(why)) => crate::util::send_or_drop(&tx, Bg::Toast(copy::password_in_file_instead(&root, &why))),
                Err(e) => {
                    log::warn!("saving the password for {root}: {e:#}");
                    crate::util::send_or_drop(&tx, Bg::Toast(copy::password_not_saved(&root, format!("{e:#}"))));
                }
            }
        });
    }

    pub(super) fn on_share_checked(&mut self, r: Result<(NetSource, String, usize), String>) {
        self.ui.set_share_checking(false);
        match r {
            Ok((src, pw, _)) => {
                self.save_secret(&src.root, pw);
                let name = src.root.clone();
                self.settings.network_sources.push(src);
                self.init_sources();
                self.settings.save();
                // Clear the form for the next share.
                self.ui.set_share_url(ss(""));
                self.ui.set_share_user(ss(""));
                self.ui.set_share_pass(ss(""));
                self.ui.set_share_group(ss(""));
                self.ui.set_share_label(ss(""));
                self.ui.set_share_form(false);
                self.ui.set_share_status(ss(""));
                self.ui.set_net_status(ss(copy::connected_reading(&name)));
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

/// The sources that need a stored secret: SMB shares and Jellyfin servers.
pub(super) fn sign_in_sources(sources: &[NetSource]) -> Vec<NetSource> {
    sources.iter().filter(|s| s.has_sign_in()).cloned().collect()
}

/// Give the SMB layer each share's sign-in, and the Jellyfin layer each
/// server's token. Blocks on the keyring (which may ask the user to unlock
/// it), so call it from a worker thread.
pub(super) fn load_sign_ins(sources: &[NetSource]) {
    for s in sources {
        let secret = crate::credentials::password(&s.root);
        if s.is_share() {
            smb::set_credentials(&s.root, &s.user, &secret.unwrap_or_default(), &s.workgroup);
        } else if let Some(token) = secret.filter(|_| s.is_jellyfin()) {
            jellyfin::set_session(jellyfin::id_of(&s.root), &s.location, &token);
        }
    }
}

/// The host of a URL ("192.168.1.20"), if it has one.
fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url).ok()?.host_str().map(str::to_string)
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
