# Changelog

All notable changes to Orpheus are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and version numbers follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.1.0] - 2026-12-19

Full release notes: [docs/release-notes-1.1.0.md](docs/release-notes-1.1.0.md).

### Added
- Share passwords are kept in the desktop keyring (freedesktop Secret Service: GNOME Keyring,
  KWallet, KeePassXC), falling back to a private file when there is none. Passwords already in
  the file move into the keyring automatically.
- Settings > Network says where share passwords are kept.
- The Flatpak may talk to the keyring (`org.freedesktop.secrets`).

### Changed
- Share passwords are loaded on a worker thread, so a locked keyring's unlock prompt never
  freezes the window.

## [1.0.0] - 2026-12-18

First stable release. Settings, the library database and playlists will stay compatible
throughout 1.x. Full release notes: [docs/release-notes-1.0.0.md](docs/release-notes-1.0.0.md).

### Added
- Gapless, bit-perfect playback through ALSA, PipeWire, PulseAudio or the system default, with a
  choice of device on each path and a bit-perfect indicator.
- FLAC, MP3, AAC, ALAC, Vorbis, WAV, AIFF, CAF and MKA decoding in-process; Opus, WavPack,
  Monkey's Audio and Musepack through FFmpeg.
- CUE sheets (external, embedded and FLAC cue blocks) with sample-exact boundaries.
- ReplayGain 2.0 playback and EBU R128 calculation, optionally written to tags.
- A unified library across local folders, DLNA media servers (Plex, Jellyfin, Emby, MiniDLNA)
  and SMB shares, with source badges in the library and play queue that can be renamed or hidden.
- A search query language for filtering and auto-playlists.
- Library tree with filter chips, an A-Z index and type-to-jump.
- Playlists, auto-playlists, playlist cover mosaics, and M3U/M3U8 import and export.
- Ratings, loved tracks, play counts and "Rebuild from library" for moved files.
- Tag editing for one or many songs, including cover art.
- Artwork and lyrics from local files, tags and online services; synced lyrics with click to seek.
- 10-band equaliser, headphone crossfeed, balance, stereo width and LADSPA plugins.
- Streaming to Sonos and other UPnP/DLNA players, with Sonos room grouping and room volumes.
- Visualisers: waveform seek bar, spectrum, radial spectrum, spectrogram, oscilloscope, peak
  meters and vintage needle VU meters, docked or in their own window.
- Hi-fi themes, accents, per-colour overrides and exportable theme presets.
- Built-in and saved layouts, quick output buttons and MPRIS 2 desktop media controls.
- `install.sh` for the main distribution families, and a Flatpak manifest with a build script.

### Changed
- Internal constants, user-facing text and UI action keys are each defined in one place, and
  shared helpers replace duplicated code.
- Long functions in the app controller, audio engine, scanner and DLNA parser are split into
  small, documented steps.

### Fixed
- Failed library writes (ratings, playlists, renames) are reported instead of being ignored.
- The streaming server reports why it couldn't start.
- A ReplayGain scan of an unusual file reports an error instead of crashing its worker.
- Notifications clear when the visualisers are hidden.
- Covers for albums on network shares are cached locally rather than saved into the share.
- Lyrics lookups only fall back to a search when there is no exact match.
- The play queue and settings report unreadable files in the log instead of silently starting afresh.

[1.1.0]: https://github.com/TenaciousGee/Orpheus/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/TenaciousGee/Orpheus/releases/tag/v1.0.0
