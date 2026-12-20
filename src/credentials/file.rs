// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! The fallback store for share passwords: a TOML file in the config folder
//! (`credentials.toml`), readable by the user only, mapping each share's
//! address to its password. Used only when no keyring is available.

use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The file's name, in the config folder.
pub const CREDENTIALS_FILE: &str = "credentials.toml";
/// Unix permissions for the file: readable and writable by the owner only.
const OWNER_ONLY_MODE: u32 = 0o600;

fn path() -> PathBuf {
    crate::config::dirs().config_dir().join(CREDENTIALS_FILE)
}

/// Every saved password, by share. A missing file is an empty map; a file
/// that can't be parsed is logged and treated as empty (it's replaced only
/// when a password is next saved).
fn read_all() -> BTreeMap<String, String> {
    let p = path();
    let Some(text) = crate::util::read_optional(&p) else { return BTreeMap::new() };
    toml::from_str(&text).unwrap_or_else(|e| {
        log::warn!("{}: {e}", p.display());
        BTreeMap::new()
    })
}

fn write_all(passwords: &BTreeMap<String, String>) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let p = path();
    if passwords.is_empty() {
        // Nothing left to keep: don't leave an empty file lying around.
        return match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| format!("removing {}", p.display())),
            _ => Ok(()),
        };
    }
    if let Some(dir) = p.parent() {
        crate::config::ensure_dir(dir);
    }
    let text = toml::to_string(passwords)?;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(OWNER_ONLY_MODE)
        .open(&p)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .with_context(|| format!("writing {}", p.display()))?;
    // `mode` applies only when the file is created; tighten an older one too.
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(OWNER_ONLY_MODE)).with_context(|| format!("restricting {}", p.display()))
}

/// The password saved for a share, if any.
pub fn password(root: &str) -> Option<String> {
    read_all().remove(root)
}

/// Save a share's password.
pub fn set(root: &str, password: &str) -> Result<()> {
    let mut all = read_all();
    all.insert(root.to_string(), password.to_string());
    write_all(&all)
}

/// Forget a share's password. Does nothing if there isn't one.
pub fn remove(root: &str) -> Result<()> {
    let mut all = read_all();
    if all.remove(root).is_some() {
        write_all(&all)?;
    }
    Ok(())
}
