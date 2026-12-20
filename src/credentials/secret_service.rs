// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! A small client for the freedesktop Secret Service API, the D-Bus
//! interface behind GNOME Keyring, KWallet (Plasma 6, or 5.97 and later),
//! KeePassXC and others.
//!
//! Specification: <https://specifications.freedesktop.org/secret-service-spec/latest/>
//!
//! Only what Orpheus needs is here: find, store and delete one secret by its
//! attributes, unlocking the keyring if it's locked. Secrets travel over the
//! session bus with the spec's "plain" algorithm. That bus is private to
//! the user's login, so this exposes them to nothing that couldn't already
//! read the user's files; the keyring itself stores them encrypted.
//!
//! Every call blocks, and unlocking can show the desktop's password prompt
//! and wait for the user, so call this from a worker thread, never the UI
//! thread.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Type, Value};

const BUS_NAME: &str = "org.freedesktop.secrets";
const SERVICE_PATH: &str = "/org/freedesktop/secrets";
const SERVICE_INTERFACE: &str = "org.freedesktop.Secret.Service";
const COLLECTION_INTERFACE: &str = "org.freedesktop.Secret.Collection";
const ITEM_INTERFACE: &str = "org.freedesktop.Secret.Item";
const SESSION_INTERFACE: &str = "org.freedesktop.Secret.Session";
const PROMPT_INTERFACE: &str = "org.freedesktop.Secret.Prompt";
const PROPERTY_LABEL: &str = "org.freedesktop.Secret.Item.Label";
const PROPERTY_ATTRIBUTES: &str = "org.freedesktop.Secret.Item.Attributes";

/// Secrets are passed unencrypted over the (per-user) session bus.
const ALGORITHM_PLAIN: &str = "plain";
/// The keyring new secrets go into: the user's login keyring, normally.
const DEFAULT_COLLECTION_ALIAS: &str = "default";
/// D-Bus "no object", returned for "no prompt needed" and "no such alias".
const NO_OBJECT: &str = "/";
const CONTENT_TYPE: &str = "text/plain; charset=utf8";
/// How long to wait for the user to answer an unlock prompt.
const PROMPT_TIMEOUT_SECS: u64 = 120;

/// A secret as the Secret Service sends it: D-Bus signature `(oayays)`.
#[derive(Debug, Serialize, Deserialize, Type)]
struct Secret {
    session: OwnedObjectPath,
    parameters: Vec<u8>,
    value: Vec<u8>,
    content_type: String,
}

/// Why a keyring operation didn't happen.
#[derive(Debug)]
pub enum Error {
    /// No keyring we can use: no Secret Service on the bus, or no default
    /// keyring set up. Callers fall back to the credentials file.
    Unavailable(String),
    /// The user closed the unlock prompt (or didn't answer in time).
    Dismissed,
    /// The keyring answered with an error.
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unavailable(why) => write!(f, "no keyring available ({why})"),
            Error::Dismissed => write!(f, "the keyring stayed locked"),
            Error::Failed(why) => write!(f, "keyring error: {why}"),
        }
    }
}

fn failed(e: impl std::fmt::Display) -> Error {
    Error::Failed(e.to_string())
}

/// An open session with the Secret Service, closed again when dropped.
pub struct SecretService {
    conn: Connection,
    service: Proxy<'static>,
    session: OwnedObjectPath,
}

impl SecretService {
    /// Connect and open a session. Fails with [`Error::Unavailable`] when
    /// there's no session bus or nothing provides the Secret Service (it is
    /// started on demand if it's installed but not running).
    pub fn connect() -> Result<SecretService, Error> {
        let unavailable = |e: zbus::Error| Error::Unavailable(e.to_string());
        let conn = Connection::session().map_err(unavailable)?;
        let service = Proxy::new(&conn, BUS_NAME, SERVICE_PATH, SERVICE_INTERFACE).map_err(unavailable)?;
        let (_output, session): (OwnedValue, OwnedObjectPath) =
            service.call("OpenSession", &(ALGORITHM_PLAIN, Value::from(""))).map_err(unavailable)?;
        Ok(SecretService { conn, service, session })
    }

    /// The keyring new secrets are stored in. [`Error::Unavailable`] if the
    /// user has none set up (creating one would mean asking them to choose a
    /// password, which is better left to their desktop's own tools).
    pub fn default_collection(&self) -> Result<OwnedObjectPath, Error> {
        let path: OwnedObjectPath = self.service.call("ReadAlias", &(DEFAULT_COLLECTION_ALIAS,)).map_err(failed)?;
        if path.as_str() == NO_OBJECT {
            return Err(Error::Unavailable("no default keyring".into()));
        }
        Ok(path)
    }

    /// The first secret whose attributes match, unlocking it if need be.
    pub fn find(&self, attributes: &HashMap<&str, &str>) -> Result<Option<String>, Error> {
        let Some(item) = self.matching_items(attributes)?.into_iter().next() else {
            return Ok(None);
        };
        let secrets: HashMap<OwnedObjectPath, Secret> = self.service.call("GetSecrets", &(vec![&item], &self.session)).map_err(failed)?;
        let secret = secrets.into_values().next().ok_or_else(|| failed("the keyring returned no secret"))?;
        String::from_utf8(secret.value).map(Some).map_err(|_| failed("the stored secret isn't text"))
    }

    /// Store a secret in the default keyring, replacing one with the same
    /// attributes.
    pub fn store(&self, label: &str, attributes: &HashMap<&str, &str>, secret: &str) -> Result<(), Error> {
        let collection_path = self.default_collection()?;
        let collection = self.proxy(&collection_path, COLLECTION_INTERFACE)?;
        let locked: bool = collection.get_property("Locked").map_err(failed)?;
        if locked {
            self.unlock(&[collection_path])?;
        }
        let properties: HashMap<&str, Value> =
            HashMap::from([(PROPERTY_LABEL, Value::from(label)), (PROPERTY_ATTRIBUTES, Value::from(attributes.clone()))]);
        let secret = Secret {
            session: self.session.clone(),
            parameters: Vec::new(),
            value: secret.as_bytes().to_vec(),
            content_type: CONTENT_TYPE.into(),
        };
        let replace = true;
        let (_item, prompt): (OwnedObjectPath, OwnedObjectPath) =
            collection.call("CreateItem", &(properties, secret, replace)).map_err(failed)?;
        self.prompt_if_needed(&prompt)
    }

    /// Delete every secret whose attributes match.
    pub fn delete(&self, attributes: &HashMap<&str, &str>) -> Result<(), Error> {
        for item in self.matching_items(attributes)? {
            let prompt: OwnedObjectPath = self.proxy(&item, ITEM_INTERFACE)?.call("Delete", &()).map_err(failed)?;
            self.prompt_if_needed(&prompt)?;
        }
        Ok(())
    }

    /// Items matching the attributes, all unlocked.
    fn matching_items(&self, attributes: &HashMap<&str, &str>) -> Result<Vec<OwnedObjectPath>, Error> {
        let (mut unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            self.service.call("SearchItems", &(attributes,)).map_err(failed)?;
        if !locked.is_empty() {
            self.unlock(&locked)?;
            unlocked.extend(locked);
        }
        Ok(unlocked)
    }

    fn unlock(&self, objects: &[OwnedObjectPath]) -> Result<(), Error> {
        let (_unlocked, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = self.service.call("Unlock", &(objects,)).map_err(failed)?;
        self.prompt_if_needed(&prompt)
    }

    /// Show the keyring's prompt (usually "enter your password to unlock")
    /// if the service asked for one, and wait for the user's answer.
    fn prompt_if_needed(&self, prompt_path: &OwnedObjectPath) -> Result<(), Error> {
        if prompt_path.as_str() == NO_OBJECT {
            return Ok(());
        }
        let prompt = self.proxy(prompt_path, PROMPT_INTERFACE)?;
        // Listen before asking, so the answer can't be missed.
        let mut completed = prompt.receive_signal("Completed").map_err(failed)?;
        let no_parent_window = "";
        prompt.call::<_, _, ()>("Prompt", &(no_parent_window,)).map_err(failed)?;
        // The signal iterator blocks without a timeout, so wait for it on
        // another thread: a prompt nobody answers mustn't hang us for ever.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let answer = completed.next().map(|m| m.body().deserialize::<(bool, OwnedValue)>().map(|(dismissed, _)| dismissed));
            // The receiver may have timed out and gone; nothing more to do then.
            let _ = tx.send(answer);
        });
        match rx.recv_timeout(Duration::from_secs(PROMPT_TIMEOUT_SECS)) {
            Ok(Some(Ok(false))) => Ok(()),
            Ok(Some(Ok(true))) | Err(_) => Err(Error::Dismissed),
            Ok(Some(Err(e))) => Err(failed(e)),
            Ok(None) => Err(failed("the keyring closed the prompt without answering")),
        }
    }

    fn proxy(&self, path: &OwnedObjectPath, interface: &'static str) -> Result<Proxy<'static>, Error> {
        let path = ObjectPath::try_from(path.as_str().to_owned()).map_err(failed)?;
        Proxy::new(&self.conn, BUS_NAME, path, interface).map_err(failed)
    }
}

impl Drop for SecretService {
    fn drop(&mut self) {
        // The service also closes sessions when we disconnect, so a failure
        // here leaks nothing.
        if let Ok(session) = self.proxy(&self.session.clone(), SESSION_INTERFACE) {
            if let Err(e) = session.call::<_, _, ()>("Close", &()) {
                log::debug!("closing the keyring session: {e}");
            }
        }
    }
}
