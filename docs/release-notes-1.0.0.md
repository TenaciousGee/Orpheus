# Orpheus 1.0.0

The first stable release of Orpheus, an audiophile music player for Linux written in Rust with a
[Slint](https://slint.dev) interface. Version numbers follow [Semantic Versioning](https://semver.org):
from here on, settings files, the library database and playlists stay compatible across 1.x releases.

![Orpheus playing a FLAC with lyrics and visualisations](https://raw.githubusercontent.com/TenaciousGee/Orpheus/v1.0.0/docs/orpheus.png)

## Highlights

### Playback
* **Bit-perfect output.** An integer (`i32`) pipeline from decoder to DAC. *Direct to hardware*
  opens the device through ALSA at each file's own sample rate and bit depth, and a
  **BIT-PERFECT** badge shows when nothing in the path changes a bit.
* **Gapless.** Encoder delay and padding are honoured, and consecutive tracks share one output
  stream, so albums play without a break.
* **Formats.** FLAC, MP3, AAC and ALAC, Vorbis, WAV, AIFF, CAF and MKA in-process (Symphonia);
  Opus, WavPack, Monkey's Audio and Musepack through FFmpeg.
* **CUE sheets.** External `.cue` files (UTF-8 or Latin-1), embedded cue sheets and FLAC cue
  blocks, with sample-exact track boundaries.
* **ReplayGain 2.0.** Track, album and automatic modes with pre-amp and clip prevention.
  Gains are calculated (EBU R128) per track or album and can be written to tags.
* **Choice of output.** Direct to hardware, PipeWire, PulseAudio or the system default, then the
  actual device on that path, independently of the desktop's default output. Switching device
  mid-track carries on from the same point.
* **Quick outputs.** A three-button selector, styled like a receiver's speaker switch, for a DAC,
  headphones or a network player.

### Library
* **One library** across local folders, Plex, Jellyfin, Emby, MiniDLNA and other DLNA media
  servers, and SMB network shares. Music that isn't on this computer carries a small badge
  ("Plex", "NAS") in the library and the play queue; badges can be renamed or switched off.
* **A proper query language** (`artist:"Bill Evans" year:1955..1965 rating>=4 -genre:christmas`)
  for filtering and for auto-playlists.
* **Library tree** of artists, albums and songs, with filter chips, an A-Z index you can click or
  drag along, and type-to-jump.
* **Upkeep.** Folders are rechecked at start-up and every 15 minutes (adjustable). Songs that have
  gone stay in playlists, marked, and **Rebuild from library** finds moved or renamed files and
  keeps their ratings and play counts.
* **Playlists** as tabs beside the queue, live auto-playlists, cover mosaics, and M3U/M3U8 import
  and export.
* **Ratings, loved tracks and play counts**, which survive rescans and unplugged drives.
* **Tag editing** for one song or many at once, including embedded cover art.
* **Artwork and lyrics** from files, folders and tags, with optional downloads from MusicBrainz,
  the Cover Art Archive and iTunes (artwork) and LRCLIB (lyrics). Synced lyrics highlight the
  current line, and clicking a line jumps to it.

### Sound
* A **10-band equaliser** with presets and automatic headroom, **headphone crossfeed**
  (bs2b-style, three strengths), balance, stereo width and **LADSPA plugins**, all in 64-bit
  processing and bypassed entirely in bit-perfect mode.

### Network players
* **Sonos and UPnP/DLNA players**, found automatically or added by address. Files are streamed
  as they are where the player supports them, and converted to WAV on the fly where it doesn't.
* **Sonos rooms and groups**: add or drop rooms and set each room's volume.
* The visualisers keep working while a network player plays, kept in step with its position.

### Look and feel
* **Visualisers**: waveform seek bar, spectrum, radial spectrum, spectrogram, oscilloscope, peak
  meters and vintage needle VU meters with true VU ballistics. Docked or in their own window.
* **Themes modelled on classic hi-fi** (Pioneer, Yamaha, Marantz, Sansui, McIntosh), plus Orpheus
  Gold, Dark, Light and Match system, with 26 accents, per-colour overrides, and saved presets you
  can export and import as `.orpheus-theme` files.
* **Layouts**: built-in presets and your own saved layouts, with resizable panels.
* **Desktop media controls** (MPRIS 2) for KDE Plasma, GNOME, media keys and KDE Connect, for
  local and network playback alike.

## Installing

**From source** (Debian/Ubuntu, Fedora/RHEL, openSUSE and Arch families):

```sh
git clone https://github.com/TenaciousGee/Orpheus.git
cd Orpheus
git checkout v1.0.0
./install.sh
```

The installer asks for `sudo` only to install system packages, installs Rust 1.95 or later with
rustup if needed, builds a release binary and adds Orpheus to your applications menu. See
`./install.sh --help` for options, including `--system`, `--set-default` and `--uninstall`.

**As a Flatpak**, built locally:

```sh
cd packaging/flatpak
./build-flatpak.sh            # add --bundle for a single orpheus.flatpak file
```

Requirements: Linux with ALSA; PipeWire or PulseAudio optional; FFmpeg optional (for Opus,
WavPack, Monkey's Audio and Musepack); libsmbclient optional (for SMB shares). Sonos and other
network players fetch music from Orpheus on TCP port 47100, which may need opening in your
firewall (the installer offers to do this for firewalld and ufw).

## Known limitations
* The equaliser, crossfeed and plugins apply to this computer's outputs only; network players
  receive the original file.
* Only LADSPA plugins are hosted (not LV2 or VST).
* Songs inside CUE sheets, and songs on media servers or network shares, can't be tag-edited
  from Orpheus.
* In the Flatpak, SMB shares aren't available (libsmbclient isn't in the runtime) and system
  LADSPA plugins aren't visible; mount the share and add it as a folder instead.
* Media server support has been tested against emulated Plex-style and MiniDLNA-style servers,
  but not yet against a real Plex Media Server. Reports are very welcome.

## Under the hood
This release also tidies the code for long-term maintenance:
* Thresholds, timeouts, sizes, file names and URLs are named constants with their units in the
  name; user-facing text lives in one module (`src/app/copy.rs`), and the action keys the UI
  sends live in another (`src/app/keys.rs`), with a test that keeps them in step with the Slint
  files.
* Shared helpers replace duplicated code for time formatting, plurals, file extensions, HTTP
  clients, byte-range serving, dither and sample conversion.
* Failures are no longer silently ignored: library writes that fail tell you, background
  failures are logged, and long functions have been split into small, documented steps.
* Fixes found on the way: the streaming server now reports why it couldn't start rather than
  failing silently; a ReplayGain scan of an unusual file reports an error instead of crashing
  its worker; notifications now clear when the visualisers are hidden; covers downloaded for
  albums on a network share are cached locally rather than written into the share; lyrics
  lookups only fall back to a search when LRCLIB has no exact match.

## Licence
Orpheus is free software under the
[GNU General Public License, version 3 or later](https://www.gnu.org/licenses/gpl-3.0.html).
Third-party licences are listed in `THIRD-PARTY-LICENSES.md`.
