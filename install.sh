#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 The Orpheus contributors
# Orpheus installer
#
# Installs everything Orpheus needs, builds it and adds it to your desktop:
#   * system build tools and libraries (ALSA, fontconfig, X11/Wayland, OpenGL, D-Bus)
#   * runtime extras: FFmpeg (Opus/WavPack/APE/Musepack), desktop file-dialog portal,
#     and the ALSA plugin for your sound server (PipeWire or PulseAudio)
#   * a Rust toolchain new enough for Slint (installed per-user with rustup if needed)
#
# Supported: Debian, Ubuntu, Mint, Pop!_OS, elementary, Zorin (apt); Fedora, RHEL,
# Rocky, Alma, CentOS Stream (dnf); openSUSE (zypper); Arch, Manjaro, EndeavourOS,
# CachyOS (pacman). Other distributions get a list of what to install by hand.
#
# Run as your normal user, from the Orpheus source folder:  ./install.sh
# The script asks for sudo only when installing system packages.

set -euo pipefail

MIN_RUST="1.95.0"
APP="orpheus"
SRC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# ---------------------------------------------------------------------------
# Options

ASSUME_YES=0
SYSTEM_WIDE=0
SKIP_DEPS=0
WITH_FFMPEG=1
UNINSTALL=0
PURGE=0
SET_DEFAULT=0
PREFIX=""

usage() {
    cat <<EOF
Usage: ./install.sh [options]

  -y, --yes            Don't ask for confirmation
      --system         Install for all users into /usr/local (uses sudo)
      --prefix DIR     Install into DIR (default: ~/.local, or /usr/local with --system)
      --skip-deps      Don't install system packages (build and install only)
      --no-ffmpeg      Don't install FFmpeg (Opus, WavPack, APE and Musepack won't play)
      --set-default    Make Orpheus the default player for common audio types
      --uninstall      Remove Orpheus (keeps your library, playlists and settings)
      --purge          With --uninstall, also delete library, settings and caches
  -h, --help           Show this help
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        -y|--yes) ASSUME_YES=1 ;;
        --system) SYSTEM_WIDE=1 ;;
        --prefix) shift; PREFIX="${1:?--prefix needs a directory}" ;;
        --prefix=*) PREFIX="${1#*=}" ;;
        --skip-deps) SKIP_DEPS=1 ;;
        --no-ffmpeg) WITH_FFMPEG=0 ;;
        --set-default) SET_DEFAULT=1 ;;
        --uninstall) UNINSTALL=1 ;;
        --purge) PURGE=1 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
    shift
done

if [[ -z "$PREFIX" ]]; then
    if [[ $SYSTEM_WIDE -eq 1 ]]; then PREFIX="/usr/local"; else PREFIX="$HOME/.local"; fi
fi

# ---------------------------------------------------------------------------
# Output helpers

if [[ -t 1 ]]; then
    GOLD=$'\e[38;5;179m'; GREEN=$'\e[32m'; RED=$'\e[31m'; YELLOW=$'\e[33m'; BOLD=$'\e[1m'; RESET=$'\e[0m'
else
    GOLD=""; GREEN=""; RED=""; YELLOW=""; BOLD=""; RESET=""
fi
step()  { printf '\n%s==>%s %s%s%s\n' "$GOLD" "$RESET" "$BOLD" "$*" "$RESET"; }
info()  { printf '    %s\n' "$*"; }
ok()    { printf '    %s✓%s %s\n' "$GREEN" "$RESET" "$*"; }
warn()  { printf '    %s!%s %s\n' "$YELLOW" "$RESET" "$*" >&2; }
die()   { printf '\n%sError:%s %s\n' "$RED" "$RESET" "$*" >&2; exit 1; }

confirm() {
    [[ $ASSUME_YES -eq 1 ]] && return 0
    local reply
    read -r -p "    $1 [Y/n] " reply || return 1
    [[ -z "$reply" || "$reply" =~ ^[Yy] ]]
}

# ---------------------------------------------------------------------------
# Privileges

SUDO=""
if [[ $EUID -ne 0 ]]; then
    if command -v sudo >/dev/null 2>&1; then
        SUDO="sudo"
    elif command -v doas >/dev/null 2>&1; then
        SUDO="doas"
    fi
elif [[ -n "${SUDO_USER:-}" && $SYSTEM_WIDE -eq 0 && "$PREFIX" == "$HOME/.local" ]]; then
    die "Please run ./install.sh as your normal user, not with sudo.
       It asks for sudo itself when installing packages, and Rust and Orpheus
       are installed for your account. (Use --system to install for all users.)"
fi

as_root() {
    if [[ $EUID -eq 0 ]]; then
        "$@"
    elif [[ -n "$SUDO" ]]; then
        $SUDO "$@"
    else
        die "Administrator rights are needed to run: $*  (install sudo, or run with --skip-deps)"
    fi
}

# Run in the install prefix, with sudo if the prefix isn't writable.
in_prefix() {
    local probe="$PREFIX"
    while [[ ! -e "$probe" ]]; do probe="$(dirname "$probe")"; done
    if [[ -w "$probe" ]]; then "$@"; else as_root "$@"; fi
}

# ---------------------------------------------------------------------------
# Uninstall

BIN="$PREFIX/bin/$APP"
APP_ID="org.orpheus.Orpheus"
DESKTOP="$PREFIX/share/applications/$APP_ID.desktop"
# Earlier versions installed the desktop file under the short name.
OLD_DESKTOP="$PREFIX/share/applications/$APP.desktop"
ICON_DIR="$PREFIX/share/icons/hicolor"
METAINFO="$PREFIX/share/metainfo/org.orpheus.Orpheus.metainfo.xml"
LICENCE_DIR="$PREFIX/share/licenses/$APP"

refresh_desktop_caches() {
    if command -v update-desktop-database >/dev/null 2>&1; then
        in_prefix update-desktop-database -q "$PREFIX/share/applications" 2>/dev/null || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        in_prefix gtk-update-icon-cache -q -t -f "$ICON_DIR" 2>/dev/null || true
    fi
}

if [[ $UNINSTALL -eq 1 ]]; then
    step "Removing Orpheus from $PREFIX"
    for f in "$BIN" "$DESKTOP" "$OLD_DESKTOP" "$METAINFO" "$ICON_DIR"/*/apps/"$APP".png "$ICON_DIR"/*/apps/"$APP_ID".png; do
        if [[ -e "$f" ]]; then in_prefix rm -f "$f"; ok "removed $f"; fi
    done
    if [[ -d "$LICENCE_DIR" ]]; then in_prefix rm -rf "$LICENCE_DIR"; ok "removed $LICENCE_DIR"; fi
    refresh_desktop_caches
    if [[ $PURGE -eq 1 ]]; then
        for d in "${XDG_CONFIG_HOME:-$HOME/.config}/orpheus" "${XDG_DATA_HOME:-$HOME/.local/share}/orpheus" "${XDG_CACHE_HOME:-$HOME/.cache}/orpheus"; do
            if [[ -d "$d" ]]; then rm -rf "$d"; ok "deleted $d"; fi
        done
    else
        info "Your library, playlists and settings were kept (use --purge to delete them)."
    fi
    printf '\n%sOrpheus has been uninstalled.%s\n' "$GREEN" "$RESET"
    exit 0
fi

[[ -f "$SRC_DIR/Cargo.toml" && -d "$SRC_DIR/src" ]] || die "Run this script from the Orpheus source folder (Cargo.toml not found)."

# ---------------------------------------------------------------------------
# Distribution detection

DISTRO_ID="unknown"; DISTRO_LIKE=""; DISTRO_NAME="Unknown Linux"
if [[ -r /etc/os-release ]]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    DISTRO_ID="${ID:-unknown}"; DISTRO_LIKE="${ID_LIKE:-}"; DISTRO_NAME="${PRETTY_NAME:-$DISTRO_ID}"
fi

PM=""
for candidate in apt-get dnf zypper pacman; do
    if command -v "$candidate" >/dev/null 2>&1; then PM="$candidate"; break; fi
done
# Prefer the family's own manager when several are present (e.g. apt on an Arch box).
case " $DISTRO_ID $DISTRO_LIKE " in
    *" debian "*|*" ubuntu "*) command -v apt-get >/dev/null && PM="apt-get" ;;
    *" fedora "*|*" rhel "*|*" centos "*) command -v dnf >/dev/null && PM="dnf" ;;
    *" suse "*|*" opensuse "*) command -v zypper >/dev/null && PM="zypper" ;;
    *" arch "*) command -v pacman >/dev/null && PM="pacman" ;;
esac

# Sound server, to pick the right ALSA bridge plugin.
SOUND_SERVER="none"
if pgrep -x pipewire >/dev/null 2>&1 || pgrep -x pipewire-pulse >/dev/null 2>&1; then
    SOUND_SERVER="pipewire"
elif pgrep -x pulseaudio >/dev/null 2>&1; then
    SOUND_SERVER="pulseaudio"
fi

# ---------------------------------------------------------------------------
# Package lists. "a|b" means "a, or b if a doesn't exist on this release".

BUILD_PKGS=(); RUNTIME_PKGS=(); OPTIONAL_PKGS=()

case "$PM" in
    apt-get)
        BUILD_PKGS=(build-essential pkg-config curl ca-certificates git
            libasound2-dev libfontconfig1-dev "libfreetype-dev|libfreetype6-dev"
            libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxi-dev libxrandr-dev
            "libgl-dev|libgl1-mesa-dev" "libegl-dev|libegl1-mesa-dev" libdbus-1-dev)
        RUNTIME_PKGS=("libasound2t64|libasound2" libxkbcommon-x11-0 "libgl1" "libegl1|libegl1-mesa"
            libwayland-client0 libwayland-cursor0 libwayland-egl1 desktop-file-utils)
        OPTIONAL_PKGS=(xdg-desktop-portal "xdg-desktop-portal-gtk|xdg-desktop-portal-kde")
        [[ $WITH_FFMPEG -eq 1 ]] && OPTIONAL_PKGS+=(ffmpeg)
        # A starter set of LADSPA effects for Settings > Sound.
        OPTIONAL_PKGS+=(swh-plugins)
        # Network shares (SMB) in the library.
        OPTIONAL_PKGS+=("libsmbclient0|libsmbclient")
        [[ $SOUND_SERVER == pipewire ]] && OPTIONAL_PKGS+=(pipewire-alsa "pipewire-bin|pipewire")
        [[ $SOUND_SERVER == pulseaudio ]] && OPTIONAL_PKGS+=(libasound2-plugins)
        [[ $SOUND_SERVER != none ]] && OPTIONAL_PKGS+=(pulseaudio-utils)
        ;;
    dnf)
        BUILD_PKGS=(gcc gcc-c++ make "pkgconf-pkg-config|pkgconfig" curl ca-certificates git
            alsa-lib-devel fontconfig-devel freetype-devel libxkbcommon-devel wayland-devel
            libX11-devel libXcursor-devel libXi-devel libXrandr-devel
            "mesa-libGL-devel|libglvnd-devel" "mesa-libEGL-devel|libglvnd-devel" dbus-devel)
        RUNTIME_PKGS=(alsa-lib libxkbcommon-x11 "mesa-libGL|libglvnd-glx" "mesa-libEGL|libglvnd-egl" desktop-file-utils)
        OPTIONAL_PKGS=(xdg-desktop-portal "xdg-desktop-portal-gtk|xdg-desktop-portal-kde")
        # Fedora ships ffmpeg-free; full ffmpeg comes from RPM Fusion if enabled.
        [[ $WITH_FFMPEG -eq 1 ]] && OPTIONAL_PKGS+=("ffmpeg|ffmpeg-free")
        OPTIONAL_PKGS+=(ladspa-swh-plugins libsmbclient)
        [[ $SOUND_SERVER == pipewire ]] && OPTIONAL_PKGS+=(pipewire-alsa pipewire-utils)
        [[ $SOUND_SERVER == pulseaudio ]] && OPTIONAL_PKGS+=(alsa-plugins-pulseaudio)
        [[ $SOUND_SERVER != none ]] && OPTIONAL_PKGS+=(pulseaudio-utils)
        ;;
    zypper)
        BUILD_PKGS=(gcc gcc-c++ make pkg-config curl ca-certificates git
            alsa-devel fontconfig-devel freetype2-devel libxkbcommon-devel wayland-devel
            libX11-devel libXcursor-devel libXi-devel libXrandr-devel
            Mesa-libGL-devel Mesa-libEGL-devel dbus-1-devel)
        RUNTIME_PKGS=(alsa libxkbcommon-x11-0 Mesa-libGL1 Mesa-libEGL1 desktop-file-utils)
        OPTIONAL_PKGS=(xdg-desktop-portal "xdg-desktop-portal-gtk|xdg-desktop-portal-kde")
        # openSUSE's own ffmpeg lacks some codecs; Packman's full build replaces it if configured.
        [[ $WITH_FFMPEG -eq 1 ]] && OPTIONAL_PKGS+=("ffmpeg-7|ffmpeg-6|ffmpeg-5|ffmpeg-4")
        OPTIONAL_PKGS+=(ladspa-swh-plugins libsmbclient0)
        [[ $SOUND_SERVER == pipewire ]] && OPTIONAL_PKGS+=(pipewire-alsa pipewire-tools)
        [[ $SOUND_SERVER == pulseaudio ]] && OPTIONAL_PKGS+=(alsa-plugins-pulse)
        [[ $SOUND_SERVER != none ]] && OPTIONAL_PKGS+=(pulseaudio-utils)
        ;;
    pacman)
        BUILD_PKGS=(base-devel pkgconf curl ca-certificates git
            alsa-lib fontconfig freetype2 libxkbcommon wayland libx11 libxcursor libxi libxrandr
            libglvnd mesa dbus)
        RUNTIME_PKGS=(libxkbcommon-x11 desktop-file-utils)
        OPTIONAL_PKGS=(xdg-desktop-portal "xdg-desktop-portal-gtk|xdg-desktop-portal-kde")
        [[ $WITH_FFMPEG -eq 1 ]] && OPTIONAL_PKGS+=(ffmpeg)
        OPTIONAL_PKGS+=(swh-plugins smbclient)
        [[ $SOUND_SERVER == pipewire ]] && OPTIONAL_PKGS+=(pipewire-alsa)
        [[ $SOUND_SERVER == pulseaudio ]] && OPTIONAL_PKGS+=(pulseaudio-alsa)
        [[ $SOUND_SERVER != none ]] && OPTIONAL_PKGS+=(libpulse)
        ;;
esac

# Is a package available in the repositories?
pkg_available() {
    case "$PM" in
        apt-get) apt-cache show "$1" >/dev/null 2>&1 ;;
        dnf) dnf -q info "$1" >/dev/null 2>&1 ;;
        zypper) zypper --non-interactive --quiet search --match-exact "$1" >/dev/null 2>&1 ;;
        pacman) pacman -Si "$1" >/dev/null 2>&1 || pacman -Qi "$1" >/dev/null 2>&1 ;;
    esac
}

pkg_installed() {
    case "$PM" in
        apt-get) dpkg-query -W -f='${Status}' "$1" 2>/dev/null | grep -q "install ok installed" ;;
        dnf|zypper) rpm -q --whatprovides "$1" >/dev/null 2>&1 ;;
        pacman) pacman -Qq "$1" >/dev/null 2>&1 || pacman -Qqs "^$1\$" >/dev/null 2>&1 ;;
    esac
}

# Resolve "a|b|c" entries to the first that is installed or available.
# Results go into RESOLVED (packages to install) and MISSING (nothing found).
RESOLVED=(); MISSING=()
resolve() {
    RESOLVED=(); MISSING=()
    local entry alt chosen
    local -a alts
    for entry in "$@"; do
        chosen=""
        IFS='|' read -r -a alts <<<"$entry"
        for alt in "${alts[@]}"; do
            if pkg_installed "$alt"; then chosen="="; break; fi
        done
        if [[ -z "$chosen" ]]; then
            for alt in "${alts[@]}"; do
                if pkg_available "$alt"; then chosen="$alt"; break; fi
            done
        fi
        if [[ -z "$chosen" ]]; then
            MISSING+=("$entry")
        elif [[ "$chosen" != "=" ]]; then
            RESOLVED+=("$chosen")
        fi
    done
}

refresh_repos() {
    case "$PM" in
        apt-get) as_root apt-get update -qq ;;
        dnf) : ;;  # dnf refreshes metadata itself
        zypper) as_root zypper --non-interactive --quiet refresh ;;
        pacman) : ;;  # 'pacman -Sy' without -u is a partial upgrade; Arch users keep their system current
    esac
}

install_pkgs() {
    if [[ $# -eq 0 ]]; then return 0; fi
    case "$PM" in
        apt-get) as_root env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends "$@" ;;
        dnf) as_root dnf install -y "$@" ;;
        zypper) as_root zypper --non-interactive install --no-recommends "$@" ;;
        pacman) as_root pacman -S --needed --noconfirm "$@" ;;
    esac
}

# ---------------------------------------------------------------------------

printf '%s%s  Orpheus installer%s\n' "$GOLD" "$BOLD" "$RESET"
info "System:        $DISTRO_NAME"
info "Packages:      ${PM:-unsupported package manager}"
info "Sound server:  $SOUND_SERVER"
info "Install into:  $PREFIX"

# ---------------------------------------------------------------------------
step "1/4  System packages"

if [[ $SKIP_DEPS -eq 1 ]]; then
    info "Skipped (--skip-deps)."
elif [[ -z "$PM" ]]; then
    warn "Your package manager isn't supported by this script. Please install:"
    info "  a C compiler and make, pkg-config, curl, git"
    info "  development files for: ALSA, fontconfig, freetype, libxkbcommon, Wayland,"
    info "  X11 (libX11, libXcursor, libXi, libXrandr), OpenGL/EGL (Mesa), D-Bus"
    info "  optional: ffmpeg, xdg-desktop-portal (+ a backend), your sound server's ALSA plugin, LADSPA plugins, libsmbclient (network shares)"
    confirm "Continue anyway?" || exit 1
else
    info "Refreshing package lists..."
    refresh_repos || warn "Could not refresh package lists; continuing with cached ones."
    resolve "${BUILD_PKGS[@]}" "${RUNTIME_PKGS[@]}"
    to_install=("${RESOLVED[@]}")
    if [[ ${#MISSING[@]} -gt 0 ]]; then
        hint="Enable your distribution's main repositories and try again."
        if [[ $PM == pacman ]]; then hint="Run 'sudo pacman -Syu' to update your system first, then try again."; fi
        die "These required packages couldn't be found in your repositories:
       ${MISSING[*]//|/ or }
       $hint"
    fi
    resolve "${OPTIONAL_PKGS[@]}"
    optional=("${RESOLVED[@]}")
    for m in "${MISSING[@]}"; do warn "not available here: ${m//|/ or }"; done

    if [[ ${#to_install[@]} -eq 0 && ${#optional[@]} -eq 0 ]]; then
        ok "Everything needed is already installed."
    else
        if [[ ${#to_install[@]} -gt 0 ]]; then info "Required: ${to_install[*]}"; fi
        if [[ ${#optional[@]} -gt 0 ]]; then info "Optional: ${optional[*]}"; fi
        confirm "Install these packages?" || die "Cancelled. (Use --skip-deps if you'll install them yourself.)"
        if [[ ${#to_install[@]} -gt 0 ]]; then
            install_pkgs "${to_install[@]}" || die "Package installation failed (see the messages above)."
        fi
        # Optional packages one at a time so one failure doesn't block the rest.
        for p in "${optional[@]}"; do
            if install_pkgs "$p" >/dev/null 2>&1; then ok "$p"; else warn "couldn't install optional package $p"; fi
        done
        ok "System packages installed."
    fi
fi

if [[ $WITH_FFMPEG -eq 1 ]] && ! command -v ffmpeg >/dev/null 2>&1; then
    warn "FFmpeg isn't installed: Opus, WavPack, APE and Musepack files won't play."
    if [[ $PM == dnf ]]; then info "  On Fedora, enable RPM Fusion and run: sudo dnf install ffmpeg"; fi
    if [[ $PM == zypper ]]; then info "  On openSUSE, add the Packman repository and run: sudo zypper install ffmpeg"; fi
fi

# ---------------------------------------------------------------------------
step "2/4  Rust toolchain (needs $MIN_RUST or newer)"

version_ge() { [[ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -1)" == "$2" ]]; }

# rustup's cargo lives in ~/.cargo/bin; make sure it wins over an old distro cargo.
export PATH="$HOME/.cargo/bin:$PATH"
rust_version() { rustc --version 2>/dev/null | awk '{print $2}' | sed 's/-.*//'; }

current="$(rust_version || true)"
if [[ -n "$current" ]] && version_ge "$current" "$MIN_RUST"; then
    ok "Rust $current is fine."
elif command -v rustup >/dev/null 2>&1; then
    info "Rust ${current:-is missing}; updating with rustup..."
    rustup toolchain install stable --profile minimal >/dev/null
    rustup default stable >/dev/null
    ok "Rust $(rust_version)."
else
    if [[ -n "$current" ]]; then
        info "The installed Rust ($current) is too old for Slint."
    fi
    info "Installing Rust for your user with rustup (https://rustup.rs) into ~/.cargo ..."
    confirm "Install Rust now?" || die "Rust $MIN_RUST or newer is required."
    command -v curl >/dev/null 2>&1 || die "curl is needed to download rustup."
    rustup_init="$(mktemp)"
    if ! curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o "$rustup_init"; then
        rm -f "$rustup_init"
        die "Couldn't download the Rust installer from https://sh.rustup.rs.
       Check your internet connection (or proxy), or install Rust yourself from
       https://rustup.rs and run ./install.sh again."
    fi
    sh "$rustup_init" -y --profile minimal --default-toolchain stable --no-modify-path || die "The Rust installer failed."
    rm -f "$rustup_init"
    # shellcheck disable=SC1091
    . "$HOME/.cargo/env"
    ok "Rust $(rust_version) installed."
fi
current="$(rust_version)"
version_ge "$current" "$MIN_RUST" || die "Rust $current is still older than $MIN_RUST."

# ---------------------------------------------------------------------------
step "3/4  Building Orpheus (the first build takes several minutes)"

cd "$SRC_DIR"
locked=()
[[ -f Cargo.lock ]] && locked=(--locked)
cargo build --release "${locked[@]}"
"$SRC_DIR/target/release/$APP" --version >/dev/null || die "The build finished but the binary doesn't run."
ok "Built $("$SRC_DIR/target/release/$APP" --version)."

# ---------------------------------------------------------------------------
step "4/4  Installing into $PREFIX"

in_prefix install -Dm755 "target/release/$APP" "$BIN"
ok "$BIN"

tmp_desktop="$(mktemp)"
sed "s|^Exec=.*|Exec=$BIN %U|" "packaging/$APP_ID.desktop" >"$tmp_desktop"
# The window identifies itself as $APP_ID, so the desktop file must carry that
# name for KDE and GNOME to show the Orpheus icon on the window and taskbar.
if [[ -e "$OLD_DESKTOP" ]]; then in_prefix rm -f "$OLD_DESKTOP"; fi
in_prefix install -Dm644 "$tmp_desktop" "$DESKTOP"
rm -f "$tmp_desktop"
ok "$DESKTOP"

# Installed under both names: some desktops look icons up by the app id.
for n in "$APP" "$APP_ID"; do
    in_prefix install -Dm644 assets/orpheus-256.png "$ICON_DIR/256x256/apps/$n.png"
done
# Extra icon sizes if an image tool is around (falls back to the 256px icon).
resize=""
command -v magick >/dev/null 2>&1 && resize="magick"
[[ -z "$resize" ]] && command -v convert >/dev/null 2>&1 && resize="convert"
if [[ -n "$resize" ]]; then
    for s in 48 64 128 512; do
        t="$(mktemp --suffix=.png)"
        if "$resize" assets/orpheus.png -resize "${s}x${s}" "$t" 2>/dev/null; then
            for n in "$APP" "$APP_ID"; do
                in_prefix install -Dm644 "$t" "$ICON_DIR/${s}x${s}/apps/$n.png"
            done
        fi
        rm -f "$t"
    done
fi
ok "icons"

if [[ -f packaging/org.orpheus.Orpheus.metainfo.xml ]]; then
    in_prefix install -Dm644 packaging/org.orpheus.Orpheus.metainfo.xml "$METAINFO"
    in_prefix install -Dm644 LICENSE "$LICENCE_DIR/LICENSE"
    in_prefix install -Dm644 THIRD-PARTY-LICENSES.md "$LICENCE_DIR/THIRD-PARTY-LICENSES.md"
fi
refresh_desktop_caches

if [[ $SET_DEFAULT -eq 1 ]] && command -v xdg-mime >/dev/null 2>&1; then
    for m in audio/flac audio/x-flac audio/mpeg audio/mp4 audio/x-m4a audio/ogg audio/opus audio/x-wavpack audio/wav audio/x-wav audio/aiff audio/x-aiff; do
        xdg-mime default "$APP.desktop" "$m" 2>/dev/null || true
    done
    ok "Orpheus is now the default audio player."
fi

# ---------------------------------------------------------------------------
# Post-install checks

echo
if [[ ":$PATH:" != *":$PREFIX/bin:"* ]]; then
    warn "$PREFIX/bin isn't on your PATH. Add this to ~/.bashrc or ~/.profile:"
    info "  export PATH=\"$PREFIX/bin:\$PATH\""
fi
first_pcm="$(find /dev/snd -maxdepth 1 -name 'pcmC*p' 2>/dev/null | head -1 || true)"
if [[ -n "$first_pcm" && ! -w "$first_pcm" ]]; then
    warn "Your account can't open sound devices directly, which bit-perfect (hw:) output needs."
    info "  Fix: sudo usermod -aG audio \"$USER\"   then log out and back in."
fi
if ! command -v xdg-desktop-portal >/dev/null 2>&1 && [[ ! -x /usr/libexec/xdg-desktop-portal && ! -x /usr/lib/xdg-desktop-portal ]]; then
    warn "No desktop portal found: the 'Add folder' and playlist file dialogs may not open."
fi

# Sonos / UPnP players fetch music from Orpheus on TCP port 47100.
STREAM_PORT=47100
if [[ $SKIP_DEPS -eq 0 ]]; then
    if command -v firewall-cmd >/dev/null 2>&1 && as_root firewall-cmd --state >/dev/null 2>&1; then
        if ! as_root firewall-cmd --query-port=$STREAM_PORT/tcp >/dev/null 2>&1; then
            info "firewalld is active. Sonos and UPnP players need to reach Orpheus on TCP port $STREAM_PORT."
            if confirm "Open port $STREAM_PORT/tcp in firewalld?"; then
                as_root firewall-cmd --permanent --add-port=$STREAM_PORT/tcp >/dev/null && as_root firewall-cmd --reload >/dev/null && ok "Opened $STREAM_PORT/tcp"
            fi
        fi
    elif command -v ufw >/dev/null 2>&1 && as_root ufw status 2>/dev/null | grep -q "Status: active"; then
        info "ufw is active. Sonos and UPnP players need to reach Orpheus on TCP port $STREAM_PORT."
        if confirm "Allow port $STREAM_PORT/tcp in ufw?"; then
            as_root ufw allow $STREAM_PORT/tcp comment "Orpheus streaming" >/dev/null && ok "Allowed $STREAM_PORT/tcp"
        fi
    fi
fi

printf '\n%s%sOrpheus is installed.%s\n' "$GREEN" "$BOLD" "$RESET"
info "Start it from your applications menu, or run:  $APP"
info "First run: open Settings and add your music folders."
info "For bit-perfect playback choose Settings > Output > 'Direct to hardware' and your DAC."
info "To remove it later:  ./install.sh --uninstall"
