# Changelog

All notable changes to Orpheus are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and version numbers follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed
- The playing song's title and artist start in line with the waveform, and the format badges end
  in line with it, rather than over the elapsed time and duration.
- A title and artist too long for the space scroll slowly to the end and back, with a pause at each
  end, instead of being cut off.

## [1.2.0] - 2026-12-27

Full release notes: [docs/release-notes-1.2.0.md](docs/release-notes-1.2.0.md).

### Added
- Native Jellyfin support. Servers on the local network are found automatically (Jellyfin's own
  discovery on UDP port 7359) or can be added by address; sign in with a Jellyfin user name and
  password and the server's music joins the library with a "Jellyfin" badge.
- Only Jellyfin's sign-in token is kept, in the desktop keyring or the private credentials file;
  the password is never stored. Remove signs Orpheus out of Jellyfin and deletes the token.
- Original files are streamed with byte-range requests (no transcoding), with covers, genres and
  format details read from Jellyfin. Sonos fetches through Orpheus, so the token stays on this
  computer.
- A server whose token stops working offers "Sign in again"; its songs are hidden, not lost.

### Fixed
- Jellyfin 10.9 and later no longer appeared in Settings > Network, because DLNA moved into an
  optional Jellyfin plugin. Adding a Jellyfin server by address now also finds that plugin, and a
  server reachable both ways is listed once.

### Changed
- DLNA servers and Jellyfin update the library through one shared routine, so songs gone from a
  server are hidden the same way for both.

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
