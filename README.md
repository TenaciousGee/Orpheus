# Orpheus

[![Release](https://img.shields.io/github/v/release/TenaciousGee/Orpheus?label=release&color=2a8a2a)](https://github.com/TenaciousGee/Orpheus/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/TenaciousGee/Orpheus/total?color=2a8a2a)](https://github.com/TenaciousGee/Orpheus/releases)

An audiophile music player for Linux, written in Rust with a [Slint](https://slint.dev) interface.
Gapless, bit-perfect playback; CUE sheets; ReplayGain 2.0; a library with a proper query language;
playlists, auto-playlists and a queue; detachable visualisations; synced lyrics;
artwork download; one library across local folders, Plex and other DLNA media servers, and SMB
network shares; and streaming to Sonos and other UPnP/DLNA players.

![Orpheus playing a FLAC with lyrics and visualisations](docs/Orpheus_main.jpg)

## Installing

```sh
./install.sh
```

Run it as your normal user from the source folder; it asks for `sudo` only to install system packages.
It detects your distribution (apt, dnf, zypper or pacman families), installs the build libraries
(ALSA, fontconfig, X11/Wayland, OpenGL/EGL, D-Bus), the runtime extras (FFmpeg, the desktop file-dialog
portal, and the ALSA plugin for PipeWire or PulseAudio), installs Rust with [rustup](https://rustup.rs)
if yours is missing or older than 1.95 (Slint 1.19's minimum), builds a release binary and adds Orpheus
to your applications menu with its icon.

| Option | Effect |
|---|---|
| `-y` | No prompts |
| `--system` | Install for all users into `/usr/local` |
| `--prefix DIR` | Install somewhere else (default `~/.local`) |
| `--skip-deps` | Don't touch system packages |
| `--no-ffmpeg` | Skip FFmpeg (Opus, WavPack, APE and Musepack then won't play) |
| `--set-default` | Make Orpheus the default player for common audio types |
| `--uninstall` | Remove Orpheus, keeping your library and settings (`--purge` deletes those too) |

On Fedora, full FFmpeg comes from RPM Fusion (the script falls back to Fedora's `ffmpeg-free`); on
openSUSE it comes from Packman. On Arch, run `sudo pacman -Syu` first if packages can't be found.

### Flatpak

To build Orpheus as a Flatpak instead (for example on CachyOS or another Arch-based system):

```sh
sudo pacman -S --needed flatpak flatpak-builder git python-aiohttp python-tomlkit
cd packaging/flatpak
./build-flatpak.sh                  # add --bundle for a single orpheus.flatpak file to copy elsewhere
```

The script adds Flathub, installs the Freedesktop 26.08 runtime and Rust toolchain, lists the Rust
crates from `Cargo.lock` with checksums (`cargo-sources.json`, so the build can run offline), builds
a slimmed FFmpeg for Opus, WavPack, APE and Musepack, then builds and installs Orpheus for your
user. On other distributions install the same four tools with your package manager.

In the Flatpak:

* Your music folder, `/run/media`, `/media` and `/mnt` are reachable. For music elsewhere:
  `flatpak override --user --filesystem=/path/to/music org.orpheus.Orpheus`.
* Settings and the library live in `~/.var/app/org.orpheus.Orpheus/`, separate from a native
  install. `./build-flatpak.sh --copy-settings` copies your existing ones across (only if the
  Flatpak has none yet).
* Direct to hardware (bit-perfect) output, PipeWire, PulseAudio, Sonos, DLNA media servers and
  media controls all work. SMB network shares don't: libsmbclient isn't part of the Flatpak
  runtime, so mount the share on your system and add it as a folder instead. LADSPA plugins
  installed on your system aren't visible inside the sandbox either.

### Building by hand

```sh
cargo build --release
./target/release/orpheus                # or: ./target/release/orpheus ~/Music/SomeAlbum
```

**FFmpeg** (`ffmpeg` and `ffprobe` on `PATH`) is an optional runtime dependency used only for Opus,
WavPack, Monkey's Audio and Musepack, which the pure-Rust decoder (Symphonia) does not handle.
Everything else is decoded in-process.

Run the test suite with `cargo test` (integration tests generate real audio with FFmpeg and are
skipped if it is missing).

## What is in it

| Requirement | Implementation |
|---|---|
| All major formats | FLAC, MP3, AAC/ALAC (MP4/M4A), Vorbis, WAV, AIFF, CAF, MKA via Symphonia; Opus, WavPack, APE, MPC via FFmpeg |
| Gapless | Encoder delay/padding honoured (LAME, Vorbis); consecutive tracks share one output stream and ring buffer, so there is no gap at all when formats match |
| Bit-perfect | Integer pipeline (`i32`) end to end; device opened at the source rate with S16/S32; DSP, volume and resampling bypassed in bit-perfect mode; status badge shows when the path really is bit-perfect |
| CUE sheets | External `.cue` (UTF-8 or Latin-1, stale `FILE` names resolved), embedded `CUESHEET` tags, native FLAC cue blocks; sample-exact ranges on the CD-frame grid |
| Playlist-led / queue-led | Everything plays through the play queue (the main panel). Playlist-led: Play or double-click replaces the queue with the album, artist or playlist. Queue-led: it is slotted in after the current track and started, keeping your queue. Dragging always inserts where you drop. Switch modes with the Playlist-led / Queue-led control in the middle of the status bar |
| ReplayGain | Track / album / auto modes, pre-amp, clip prevention, untagged fallback. Calculation (EBU R128, -18 LUFS) per track or per album, stored in the library and optionally written to tags |
| Visualisations | Waveform seek bar (centred in the window), spectrum, a radial spectrum (spokes radiate from a pulsing centre, thickening outwards for perspective, with peak markers that drift back towards the centre, and automatic gain so it fills the circle on quiet and loud recordings alike), spectrogram, oscilloscope, peak meters with hold and clip LEDs, bar VU meters, and vintage needle VU meters with true VU scale and ballistics, lamp-lit in each theme's colours. Docked panel or a separate window; each view can be toggled; colours follow the theme, or choose Gold, Ice, Fire or Mono |
| Output configuration | Choose the path (Direct to hardware, PipeWire, PulseAudio or system default) and then the actual device on it (e.g. your USB DAC), independently of the desktop's default output. Native ALSA output with S16/S24/S24_3/S32/float negotiation, resampling fallback, buffer size, TPDF dither; switching device mid-track resumes at the same position |
| Search & filtering | Multiple library folders; query language across tags, stats, formats, dates and playlist membership (below) |
| Library upkeep | Folders are checked for new, changed and removed music at every start-up and every 15 minutes (adjustable). Removed songs disappear from the library; in playlists they stay, struck through and marked with a red cross, with a Rebuild from library button that finds songs that were moved or renamed (matching title, artist, album, length and file name) and carries over their ratings and play counts |
| Network library | Music on Plex, Jellyfin, Emby, MiniDLNA, Synology and other DLNA/UPnP media servers, and on SMB shares (a NAS or another computer), joins the same library as your folders. Albums that aren't stored on this computer carry a small badge naming where they live ("Plex", "NAS"…), in the library pane and beside the album in the play queue and playlists; you can rename the badges, and switch them off for either place in Settings > Network. Local music has none. The same album held locally and on a server appears twice, once with the badge. Everything works as for local files: gapless playback, seeking, waveforms, visualisers, artwork, ReplayGain, playlists, and streaming on to Sonos. See [Media servers and network shares](#media-servers-and-network-shares) |
| Playlists | Static playlists (open as tabs beside the queue; drag to reorder, drop to add), live auto-playlists, "save queue as playlist". Each playlist shows a mosaic of its main albums' covers (up to four slices, biggest share first) |
| M3U / M3U8 | Import and export (relative paths, `file://` URLs, Latin-1 fallback; CUE tracks round-trip) |
| Ratings, plays, loved | Stars and hearts in the list and Now Playing; play counted at 50% or 4 minutes; stats survive rescans and unmounted drives |
| Artwork | Embedded, folder images, cache; downloads from MusicBrainz / Cover Art Archive with an iTunes fallback, optionally saved as `cover.jpg` |
| Library tree | Artist > Album > Song tree with filter chips (all, recent, most played, loved, top rated, hi-res) and a filter box using the search language. Multi-select with Ctrl/Shift and drag into the queue or onto a playlist. An A-Z index beside the artists jumps to a letter: click it, or drag along it with the letter shown large as you go (# is for names starting with a number or symbol; letters with no artists are dimmed). Or just type: a letter jumps to the first artist starting with it (or the nearest one after it), and typing more letters quickly narrows it (typing "bea" finds Beach Boys before Beatles). Library and Playlists are tabs you can reorder by dragging, or show stacked with a movable divider |
| Tag editing | Right-click songs, albums or artists: Edit tags. Title, artist, album, album artist, genre, mood, year, track, disc, BPM, composer and comment, for one song or many at once (fields that differ are left alone unless you type), plus setting or removing embedded cover art. Written with lofty to FLAC, MP3, M4A, Ogg, Opus, WavPack, APE and more |
| Sound processing | Settings > Sound: 10-band graphic equaliser with presets and automatic headroom, headphone crossfeed (bs2b-style, three strengths), balance, stereo width (mono to extra wide), and LADSPA plugins (swh, CMT, TAP and others) with their controls, chained in any order. 64-bit processing; bypassed entirely in bit-perfect mode. A DSP badge shows when it's active |
| Sonos rooms | While playing to Sonos, the rooms button in the transport bar lists every room: tick rooms to add them to the group or untick to drop them, and set each room's volume |
| Desktop media controls | MPRIS 2: KDE Plasma's media controller and lock screen, GNOME's top bar, keyboard media keys and KDE Connect show the track, artwork and position, and can play, pause, skip, seek, change volume, shuffle and repeat. Works for network players too |
| Themes and colours | Eight themes plus Match system (see below), 26 accent colours, live switching; the visualiser window follows too |
| Quick output switching | A three-button output selector at the top right, styled like a receiver's speaker selector. Each button can be a bit-perfect DAC, headphones via PipeWire or PulseAudio, or a Sonos or UPnP player; pick them in Settings > Quick outputs |
| Customisable layout | Presets (Orpheus Default, which shows the meters and vintage VU, Now Playing, Visualiser, Compact, Studio), resizable panels, per-visual toggles, detachable visualiser. Save your own layouts from the Layout menu (Save current layout…) and delete them there too; built-in names are reserved. All remembered, including the queue between sessions |
| Lyrics | Sidecar `.lrc`, embedded tags, or [LRCLIB](https://lrclib.net); synced lyrics scroll and highlight the current line; click any synced line to jump to that point in the song. Show or hide the lyrics with the arrow (or the heading) in the lyrics header. The online search button appears only when no lyrics were found |
| Sonos / network players | Discovery by SSDP on every network interface plus a scan for Sonos on the local subnet (works when a firewall blocks discovery replies), or add a player by IP. Sonos rooms and groups are listed as such and controlled through the group coordinator, with group volume. Files are streamed as-is where the player supports them; CUE tracks, unsupported codecs and anything beyond the player's limits (16-bit on Sonos S1, 48 kHz on all Sonos) are converted to WAV on the fly. The chosen player is remembered. Orpheus follows the player when it moves on to the next track by itself, and each output keeps its own volume (a network player's own volume is read back from it, including changes made in the Sonos app). The visualisers keep working: Orpheus silently decodes the same track and keeps it in step with the position the player reports, which it polls four times a second to catch each second ticking over. Their meters read as they would on your local output at its volume. Expect them to be within a fraction of a second of what you hear; if the track can't be decoded locally the visuals panel is dimmed with a note |

![Selecting the quick outputs](docs/Orpheus_quick_output_selector.jpg)

![Playlists](docs/Orpheus_playlists.jpg)

![Visualisations](docs/Orpheus_visualisations.jpg)

### Search language

```
miles blue                    free text (title, artist, album, genre, path)
artist:"Bill Evans"           field contains        artist="Bill Evans"   exact
year:1955..1965   year>=1990  ranges and comparisons
rating>=4  plays>10  loved:yes
bits:24  rate>=96000  format:flac  duration>600
added<30  played<7            within the last N days
playlist:"Late Night"         tracks that are in a playlist
mood:calm  bpm:120..130  root:Archive  cue:yes
-genre:christmas              negation
jazz OR blues                 alternatives (AND binds tighter)
```

Sort specs for auto-playlists: `artist, year, album, disc, track`, `plays desc`, `random`, etc.

### Keyboard

`Space` play/pause, `Delete` removes the selected queue or playlist rows, `Alt+Left/Right` previous/next.
Type letters or digits to jump to an artist in the library (it brings the Library tab forward). Click, Ctrl-click and Shift-click
to select (in the tree and the queue); drag to add or reorder; double-click to play; right-click
for menus. Files and folders can also be dropped in from a file manager.

## Choosing an output (and bit-perfect playback)

**Settings > Output** (or click the output name in the status bar) has two choices:

* **Output path**: *Direct to hardware* talks to the DAC through ALSA with nothing in between. It
  opens the device at each file's own sample rate and bit depth, which is the only bit-perfect
  path; while Orpheus uses it, other applications can't play through that device. *PipeWire* and
  *PulseAudio* play through your sound server alongside other applications. *System default
  output* goes wherever your desktop sends sound.
* **Device**: the real devices on that path, for example "Arcam rPAC" or "HDA Intel PCH". On the
  PipeWire and PulseAudio paths you can pick a specific device, so a USB DAC can be used without
  changing your desktop's default output (your headphones stay the default for everything else).

For bit-perfect playback choose *Direct to hardware*, your DAC, and tick **Bit-perfect mode**. The
**BIT-PERFECT** badge appears in the transport bar when the path really is bit-perfect.

## Sonos and other network players

![Multi network player selection](docs/Orpheus_sonos_rooms.jpg)

Players are found automatically (also at start-up when one was chosen before). If yours doesn't
appear:

1. Make sure Orpheus and the player are on the same network (not a guest Wi-Fi).
2. Add it by IP address in **Settings > Output** (the Sonos app shows it under *Settings > System >
   About My System*). Added addresses are remembered.
3. The player fetches music from Orpheus on **TCP port 47100**. If your firewall is on, allow it
   (`install.sh` offers to do this for firewalld and ufw), for example
   `sudo firewall-cmd --permanent --add-port=47100/tcp && sudo firewall-cmd --reload` or
   `sudo ufw allow 47100/tcp`.   
   
## Media servers and network shares

Open **Settings > Network**.

**Media servers.** Orpheus looks for DLNA/UPnP servers when the tab opens: by SSDP, and by checking
the local network for Plex's (32469) and MiniDLNA's (8200) DLNA ports, which helps where a
firewall drops discovery replies. Choose **Add to library** beside a server, or type its address
(for example `192.168.1.20`, `192.168.1.20:32469` or a description URL) and press **Add**.

* **Plex:** turn on its DLNA server in Plex Web App under *Settings > Server > DLNA*
  ([Plex support](https://support.plex.tv/?p=38893)). Plex doesn't offer DLNA search, so Orpheus
  reads its *Albums* view; this takes a little longer on very large libraries, and happens in the
  background.
* Other servers are asked for every song in one search where they support it, otherwise their
  folders are read, skipping views that repeat the same songs (genres, years, recently added,
  playlists).
* Orpheus asks for the original files, not transcoded copies, and streams them with byte-range
  requests, so seeking is instant and nothing is downloaded in full.
* Covers come from the server. If a server changes address, Orpheus finds it again and keeps
  your ratings, play counts and playlists.

**Network shares (SMB).** Choose **Add a network share…** and give the address
(`smb://nas/music`, `\\nas\music\Albums` or `nas/music`), a user name and password (leave both
empty for guest access) and, if you like, the badge to show. Orpheus checks it can open the share
before adding it, then reads it like a music folder: tags, embedded and folder covers, CUE sheets
and `.lrc` lyrics all work, and later scans only re-read files that changed. Nothing is mounted.
Shares use the system's libsmbclient (part of Samba, installed on most desktops; `install.sh`
offers it), loaded when needed; without it, Settings says so and everything else works.

Passwords are kept in `~/.config/orpheus/credentials.toml`, readable only by you (not in your
desktop's keyring). Servers and shares are re-read with the regular library scan. If one can't be
reached, its songs are hidden until it's back (Settings shows why), and **Remove** hides them
too; either way ratings, play counts and playlists are kept for when it returns.

## Themes

![Themes](docs/Orpheus_main_themes.jpg)

![Orpheus with Mcintosh theme](docs/Orpheus_main_mcintosh_theme.jpg)

Each equipment theme maps the hi-fi onto the window: the transport bar is the
faceplate, the seek bar, visualisers and output selector are the dial window,
and their lighting and needles take the unit's lamp colours.

| Theme | Faceplate | Dial window and lighting | Accent |
|---|---|---|---|
| Orpheus Gold | Black | Gold | Gold |
| Pioneer (after the SX-838) | Silver | Black glass, ice-blue lamps, red pointer | Ice blue |
| Yamaha (after the CR-2020, light) | Satin aluminium | Warm incandescent lamps | Amber |
| Marantz (after the 2230) | Champagne | Marantz blue dial, red needle | Marantz blue |
| Sansui (after the 9090DB) | Silver | Black glass, blue dial, orange needle | Orange |
| McIntosh (after the MA5300) | Black glass, red power-lamp play button | Blue watt meters, green logo lighting | McIntosh green |
| Dark / Light | Neutral | Follows the accent | Blue (any accent) |
| Match system | Dark or Light, from the desktop portal, GNOME or KDE setting, checked every few seconds | | |

Every colour can also be set individually in Settings > Colours (each panel, text, faceplate, play button, visuals and VU meters). A changed colour shows a Revert button to put just that one back. Choosing a theme always resets them all, so you can get back to the original design. Your combination of theme, accent and colours can be saved as a named preset (built-in names are reserved and can't be overwritten), and presets can be exported to and imported from `.orpheus-theme` files to share.

Choosing an accent colour recolours selections and controls. On the
equipment themes the dial lighting stays true to the unit; on Orpheus Gold,
Dark and Light it follows the accent.

## Architecture

```
src/
  audio/decoder.rs     Symphonia + FFmpeg fallback, integer PCM, gapless trimming, CUE ranges
  audio/engine.rs      engine thread, native ALSA output, lock-free ring, gapless joins, seek flush
  audio/devices.rs     output routes and real devices (ALSA cards, PipeWire and PulseAudio sinks)
  audio/resample.rs    rubato FFT resampler (only when the device cannot do the source rate)
  audio/analysis.rs    FFT spectrum, radial spectrum, spectrogram, scope, peak/VU ballistics (from the DAC feed)
  audio/replaygain.rs  EBU R128 scanning and playback gain
  audio/waveform.rs    cached waveform overview for the seek bar
  library/             SQLite schema, scanner (folders and SMB shares), query compiler, source badges
  vfs/                 one way to open music: local files, media server URLs (HTTP ranges), SMB (libsmbclient)
  playlist/            play queue (shuffle/repeat/history), M3U
  online/              artwork, lyrics, UPnP/Sonos discovery, control and streaming, DLNA media servers
  themes.rs            theme definitions, accent colours, desktop light/dark detection
  app/                 UI controller: queue and tabs, library/playlist trees, output, quick outputs, appearance
  app/copy.rs          every message the app shows, in one place
  app/keys.rs          the action keys the Slint UI sends (a test checks them against ui/*.slint)
  net.rs, util.rs      shared HTTP clients and timeouts; small helpers (time formatting, plurals, paths)
ui/                    Slint markup: theme, widgets, main window, visualiser window
```

Settings live in `~/.config/orpheus/settings.toml`, the library in
`~/.local/share/orpheus/library.db`, and caches (waveforms, artwork, lyrics) in `~/.cache/orpheus`.

## Status and known limitations

* Sound processing (EQ, crossfeed, plugins) applies to this computer's outputs only: network
  players receive the original file. Changes are heard after the ~1 second already buffered.
* Only LADSPA plugins are hosted (mono and stereo effects); LV2 and VST plugins are not.
* Songs inside CUE sheets take their names from the .cue file, so the tag editor skips them.
* Songs on media servers and network shares can't be tag-edited from Orpheus (edit them on the
  server, or where the files live).
* Media server support has been tested against local Plex Media Server (browse only) and SMB against a real Samba share with a password.

## Online services

Orpheus queries these only when the matching option is enabled in **Settings > Online**:
[MusicBrainz](https://musicbrainz.org/doc/MusicBrainz_API) and
[Cover Art Archive](https://coverartarchive.org/) for artwork, the iTunes Search API as a fallback,
and [LRCLIB](https://lrclib.net/) for lyrics.

## Licence

Orpheus is free software, licensed under the
[GNU General Public License, version 3 or later](https://www.gnu.org/licenses/gpl-3.0.html)
(`GPL-3.0-or-later`); the full text is in [LICENSE](LICENSE). You may use, study, share and
modify it; if you distribute it, or a modified version, you must do so under the same licence
and make the source available. It comes with no warranty.

Orpheus is built with [Slint](https://slint.dev), used under Slint's GPLv3 option, and with
other open-source libraries under permissive or GPL-compatible licences (MIT, Apache-2.0, BSD,
ISC, Zlib, MPL-2.0 and others), listed in [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md).
The installer puts both files in `/usr/local/share/licenses/orpheus/` (or under your chosen
prefix), and Settings > About shows the licence notice.

Each source file carries an `SPDX-License-Identifier: GPL-3.0-or-later` header.

