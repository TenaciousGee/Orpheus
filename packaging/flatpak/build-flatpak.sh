#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 The Orpheus contributors
#
# Build Orpheus as a Flatpak and install it for your user.
#
#   ./build-flatpak.sh                  build and install
#   ./build-flatpak.sh --bundle         also write orpheus.flatpak, a single file
#                                       you can copy to another computer and
#                                       install with: flatpak install orpheus.flatpak
#   ./build-flatpak.sh --copy-settings  copy your existing Orpheus settings and
#                                       library into the Flatpak's own folders
#
# Needs flatpak, flatpak-builder, git and Python 3 with aiohttp and tomlkit
# (CachyOS / Arch: sudo pacman -S --needed flatpak flatpak-builder git python-aiohttp python-tomlkit).

set -euo pipefail

APP_ID=org.orpheus.Orpheus
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
BUNDLE=0
COPY_SETTINGS=0

for a in "$@"; do
    case "$a" in
        --bundle) BUNDLE=1 ;;
        --copy-settings) COPY_SETTINGS=1 ;;
        -h|--help) sed -n '5,15p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "Unknown option: $a (try --help)" >&2; exit 1 ;;
    esac
done

info() { printf '\033[1;32m==>\033[0m %s\n' "$*"; }
die() { printf '\033[1;31mError:\033[0m %s\n' "$*" >&2; exit 1; }

for c in flatpak flatpak-builder git python3; do
    command -v "$c" >/dev/null 2>&1 || die "$c is missing. On CachyOS / Arch: sudo pacman -S --needed flatpak flatpak-builder git python-aiohttp python-tomlkit"
done
python3 -c 'import aiohttp, tomlkit' 2>/dev/null ||
    die "Python's aiohttp and tomlkit are missing. On CachyOS / Arch: sudo pacman -S --needed python-aiohttp python-tomlkit"

info "Making sure Flathub is available (for the runtime and the Rust toolchain)"
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo

# The Rust crates Orpheus uses, pinned with checksums, so the build itself can
# run offline as Flatpak requires. Remade whenever Cargo.lock changes.
SOURCES="$HERE/cargo-sources.json"
if [[ ! -s "$SOURCES" || "$ROOT/Cargo.lock" -nt "$SOURCES" ]]; then
    info "Listing Rust crates from Cargo.lock (flatpak-builder-tools)"
    TOOLS="$(mktemp -d)"
    trap 'rm -rf "$TOOLS"' EXIT
    git clone -q --depth 1 https://github.com/flatpak/flatpak-builder-tools "$TOOLS/flatpak-builder-tools"
    python3 "$TOOLS/flatpak-builder-tools/cargo/flatpak-cargo-generator.py" "$ROOT/Cargo.lock" -o "$SOURCES"
fi

info "Building (the first build downloads the runtime and SDK, about 1 GB, and compiles FFmpeg)"
cd "$HERE"
flatpak-builder --user --install --force-clean --install-deps-from=flathub \
    --repo=repo --state-dir=.flatpak-builder build-dir "$APP_ID.yml"

if [[ $BUNDLE -eq 1 ]]; then
    info "Writing orpheus.flatpak"
    flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo repo orpheus.flatpak "$APP_ID"
    info "Bundle: $HERE/orpheus.flatpak"
fi

if [[ $COPY_SETTINGS -eq 1 ]]; then
    # A Flatpak keeps its own settings, library and caches under ~/.var/app.
    VAR="$HOME/.var/app/$APP_ID"
    for pair in "${XDG_CONFIG_HOME:-$HOME/.config}/orpheus:$VAR/config/orpheus" \
                "${XDG_DATA_HOME:-$HOME/.local/share}/orpheus:$VAR/data/orpheus"; do
        from="${pair%%:*}"; to="${pair#*:}"
        if [[ -d "$from" && ! -e "$to" ]]; then
            mkdir -p "$(dirname "$to")"
            cp -a "$from" "$to"
            info "Copied $from to $to"
        elif [[ -e "$to" ]]; then
            info "Kept the Flatpak's existing $(basename "$(dirname "$to")") folder (nothing copied)"
        fi
    done
fi

info "Done. Start Orpheus from your applications menu, or: flatpak run $APP_ID"
