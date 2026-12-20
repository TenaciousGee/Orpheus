// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Orpheus: an audiophile music player for Linux.

mod app;
mod audio;
mod config;
mod credentials;
mod cue;
#[cfg(test)]
mod integration_tests;
mod library;
mod model;
mod mpris;
mod net;
mod online;
mod playlist;
mod themes;
mod util;
mod vfs;

/// Desktop application id: matches the installed .desktop file, so the
/// window and media controls get the Orpheus icon.
pub const APP_ID: &str = "org.orpheus.Orpheus";
/// MPRIS bus name suffix (org.mpris.MediaPlayer2.orpheus).
pub const MPRIS_NAME: &str = "orpheus";

slint::include_modules!();

/// The licence notice shown by `--version` and in Settings > About.
pub const NOTICE: &str = "Copyright (C) 2026 The Orpheus contributors\n\
Licence GPLv3+: GNU GPL version 3 or later <https://www.gnu.org/licenses/gpl-3.0.html>.\n\
This is free software: you are free to change and redistribute it.\n\
There is NO WARRANTY, to the extent permitted by law.";

fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            println!("orpheus {}\n{}", env!("CARGO_PKG_VERSION"), NOTICE);
            return Ok(());
        }
        Some("--help" | "-h") => {
            println!(
                "Orpheus {}: audiophile music player\n\nUsage: orpheus [FILE|FOLDER|PLAYLIST.m3u8]...\n\n  Files and folders given on the command line are played immediately.\n\n  -h, --help       Show this help\n  -V, --version    Show the version",
                env!("CARGO_PKG_VERSION")
            );
            return Ok(());
        }
        _ => {}
    }
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,symphonia=warn,lofty=warn")).init();
    let ui = AppWindow::new()?;
    // After the platform exists but before any window is shown: lets KDE/GNOME
    // match our windows to org.orpheus.Orpheus.desktop, so they show the
    // Orpheus icon rather than a generic one.
    if let Err(e) = slint::set_xdg_app_id(APP_ID) {
        log::warn!("could not set the application id: {e}");
    }
    let app = app::App::new(ui.clone_strong())?;
    let paths: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    if !paths.is_empty() {
        app.borrow_mut().open_paths(&paths);
    }
    ui.show()?;
    slint::run_event_loop_until_quit()?;
    Ok(())
}
