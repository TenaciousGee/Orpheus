// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Where network share passwords are kept.
//!
//! The desktop keyring (GNOME Keyring, KWallet, KeePassXC: anything that
//! provides the freedesktop Secret Service) is used whenever there is one.
//! Without one, passwords go in a file only the user can read, as earlier
//! versions did. Passwords found in that file are moved into the keyring
//! the first time they're needed once a keyring is available.
//!
//! Keyring calls block and may show an unlock prompt, so [`password`],
//! [`save`] and [`forget`] belong on worker threads. [`remember`] is cheap
//! and safe anywhere. Lookups are cached for the session, and the cache lock
//! also makes sure only one thread talks to the keyring at a time (so two
//! threads never put up two unlock prompts).

mod file;
mod secret_service;

pub use file::CREDENTIALS_FILE;

use secret_service::{Error, SecretService};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// Keyring attributes that identify Orpheus's secrets. `xdg:schema` is the
/// convention libsecret and Seahorse use to group an application's items.
const SCHEMA_ATTRIBUTE: &str = "xdg:schema";
const SCHEMA: &str = "org.orpheus.Orpheus.SharePassword";
const SHARE_ATTRIBUTE: &str = "share";

/// Where a password ended up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    Keyring,
    File,
}

/// The result of [`save`].
#[derive(Debug)]
pub enum Saved {
    /// The share has no password, so there was nothing to save.
    NotNeeded,
    /// In the keyring.
    InKeyring,
    /// In the file, because there's no keyring.
    InFile,
    /// In the file, because the keyring is there but refused (the user
    /// closed its unlock prompt, say). The reason is kept for the message.
    InFileInstead(String),
}

/// Passwords looked up so far this session (`None`: the share has none).
fn cache() -> MutexGuard<'static, HashMap<String, Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    // A panic while holding the lock can't leave the map half-updated.
    CACHE.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn attributes(root: &str) -> HashMap<&str, &str> {
    HashMap::from([(SCHEMA_ATTRIBUTE, SCHEMA), (SHARE_ATTRIBUTE, root)])
}

/// The label the keyring's own manager (Seahorse, KWallet Manager) shows.
fn label(root: &str) -> String {
    format!("Orpheus: {root}")
}

/// Where new passwords will be saved: the keyring if one is set up. Doesn't
/// unlock anything or show a prompt.
pub fn store_in_use() -> Store {
    match SecretService::connect().and_then(|s| s.default_collection()) {
        Ok(_) => Store::Keyring,
        Err(e) => {
            log::info!("share passwords will be kept in {CREDENTIALS_FILE}: {e}");
            Store::File
        }
    }
}

/// Note a password just entered, so lookups find it at once while
/// [`save`] stores it in the background.
pub fn remember(root: &str, password: &str) {
    cache().insert(root.to_string(), Some(password.to_string()).filter(|p| !p.is_empty()));
}

/// The saved password for a share, if it has one. May show the keyring's
/// unlock prompt the first time.
pub fn password(root: &str) -> Option<String> {
    let mut cache = cache();
    if let Some(known) = cache.get(root) {
        return known.clone();
    }
    let found = look_up(root);
    cache.insert(root.to_string(), found.clone());
    found
}

/// Keyring first, then the file. A password found only in the file is moved
/// into the keyring if there is one.
fn look_up(root: &str) -> Option<String> {
    let keyring = match SecretService::connect() {
        Ok(k) => k,
        Err(e) => {
            log::debug!("{e}");
            return file::password(root);
        }
    };
    match keyring.find(&attributes(root)) {
        Ok(Some(pw)) => return Some(pw),
        Ok(None) => {}
        // Fall through to the file: it may hold the password from before.
        Err(e) => log::warn!("looking up the password for {root}: {e}"),
    }
    let pw = file::password(root)?;
    match keyring.store(&label(root), &attributes(root), &pw) {
        Ok(()) => match file::remove(root) {
            Ok(()) => log::info!("moved the password for {root} into the keyring"),
            Err(e) => log::warn!("the password for {root} is now in the keyring, but removing it from the file failed: {e:#}"),
        },
        Err(e) => log::debug!("leaving the password for {root} in {CREDENTIALS_FILE}: {e}"),
    }
    Some(pw)
}

/// Save a share's password: in the keyring if there is one, otherwise in the
/// file. An empty password means the share needs none, and forgets any.
pub fn save(root: &str, password: &str) -> anyhow::Result<Saved> {
    if password.is_empty() {
        forget(root);
        return Ok(Saved::NotNeeded);
    }
    let _serialised = cache();
    let in_keyring = SecretService::connect().and_then(|k| k.store(&label(root), &attributes(root), password));
    match in_keyring {
        Ok(()) => {
            // Don't leave an older copy behind in the file.
            if let Err(e) = file::remove(root) {
                log::warn!("removing the old copy of the password for {root}: {e:#}");
            }
            Ok(Saved::InKeyring)
        }
        Err(Error::Unavailable(why)) => {
            log::debug!("no keyring ({why}); saving the password for {root} in {CREDENTIALS_FILE}");
            file::set(root, password)?;
            Ok(Saved::InFile)
        }
        Err(e) => {
            log::warn!("saving the password for {root} in the keyring: {e}");
            file::set(root, password)?;
            Ok(Saved::InFileInstead(e.to_string()))
        }
    }
}

/// Forget a share's password everywhere it might be. Failures are logged:
/// the share is going anyway, and a stale entry does no harm.
pub fn forget(root: &str) {
    let mut cache = cache();
    cache.remove(root);
    match SecretService::connect() {
        Ok(k) => {
            if let Err(e) = k.delete(&attributes(root)) {
                log::warn!("removing the password for {root} from the keyring: {e}");
            }
        }
        Err(e) => log::debug!("{e}"),
    }
    if let Err(e) = file::remove(root) {
        log::warn!("removing the password for {root} from {CREDENTIALS_FILE}: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a running Secret Service with an unlocked default keyring:
    /// ORPHEUS_KEYRING_TEST=1 cargo test keyring -- --ignored
    #[test]
    #[ignore]
    fn keyring_round_trip() {
        if std::env::var("ORPHEUS_KEYRING_TEST").is_err() {
            return;
        }
        let root = "smb://orpheus-test.invalid/share";
        let k = SecretService::connect().expect("a Secret Service");
        k.store(&label(root), &attributes(root), "s3cret word").expect("stored");
        assert_eq!(k.find(&attributes(root)).expect("found").as_deref(), Some("s3cret word"));
        k.store(&label(root), &attributes(root), "changed").expect("replaced");
        assert_eq!(k.find(&attributes(root)).expect("found").as_deref(), Some("changed"));
        k.delete(&attributes(root)).expect("deleted");
        assert_eq!(k.find(&attributes(root)).expect("searched"), None);
    }

    /// Needs a Secret Service, as above. Points the config folder at a
    /// temporary one, so run it on its own:
    /// ORPHEUS_KEYRING_TEST=1 cargo test passwords_move -- --ignored --test-threads=1
    #[test]
    #[ignore]
    fn passwords_move_from_the_file_into_the_keyring() {
        if std::env::var("ORPHEUS_KEYRING_TEST").is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("orpheus-cred-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        // SAFETY: this test runs alone (see above), so nothing reads the environment meanwhile.
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &dir) };
        let root = "smb://orpheus-migrate.invalid/music";

        // A password saved by an earlier version, in the file.
        file::set(root, "from-the-file").expect("file written");
        assert_eq!(password(root).as_deref(), Some("from-the-file"));
        assert_eq!(file::password(root), None, "moved out of the file");
        let k = SecretService::connect().expect("a Secret Service");
        assert_eq!(k.find(&attributes(root)).expect("searched").as_deref(), Some("from-the-file"));

        // Saving a new one goes to the keyring.
        assert!(matches!(save(root, "new").expect("saved"), Saved::InKeyring));
        assert_eq!(k.find(&attributes(root)).expect("searched").as_deref(), Some("new"));
        assert_eq!(file::password(root), None);

        forget(root);
        assert_eq!(k.find(&attributes(root)).expect("searched"), None);
        assert_eq!(password(root), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With no Secret Service on the bus, passwords go in the file.
    /// ORPHEUS_NO_KEYRING_TEST=1 cargo test falls_back -- --ignored --test-threads=1
    #[test]
    #[ignore]
    fn falls_back_to_the_file_without_a_keyring() {
        if std::env::var("ORPHEUS_NO_KEYRING_TEST").is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("orpheus-nokeyring-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        // SAFETY: this test runs alone (see above).
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &dir) };
        let root = "smb://orpheus-fallback.invalid/music";
        assert_eq!(store_in_use(), Store::File);
        assert!(matches!(save(root, "pw").expect("saved"), Saved::InFile));
        assert_eq!(file::password(root).as_deref(), Some("pw"));
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join("orpheus").join(CREDENTIALS_FILE)).expect("file").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "readable by the owner only");
        forget(root);
        assert_eq!(file::password(root), None);
        assert!(!dir.join("orpheus").join(CREDENTIALS_FILE).exists(), "an empty file isn't left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Needs a Secret Service whose keyring is locked and holds a password
    /// for smb://locked.invalid/m, and someone (or a script) to answer the
    /// unlock prompt: ORPHEUS_KEYRING_TEST=1 cargo test locked_lookup -- --ignored
    #[test]
    #[ignore]
    fn locked_lookup_unlocks_the_keyring() {
        if std::env::var("ORPHEUS_KEYRING_TEST").is_err() {
            return;
        }
        let k = SecretService::connect().expect("a Secret Service");
        let found = k.find(&attributes("smb://locked.invalid/m"));
        assert_eq!(found.expect("unlocked and found").as_deref(), Some("lockedpw"));
    }
}
