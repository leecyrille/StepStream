#!/bin/sh
# Installs StepStream on any Linux, or updates it. One command for all of them:
#
#   wget -qO- https://stepstreamgame.com/install.sh | bash
#
# (No wget? "curl -fsSL" instead of "wget -qO-".) It finds out what it runs on:
#   Batocera                                      Ports, with packaging/batocera/install.sh
#   Ubuntu, Linux Mint, Debian, Raspberry Pi OS   the .deb, with apt
#   any other Linux                               the zip, in ~/.local/share/StepStream
#
# Options (after "bash -s --" when piped, e.g. "| bash -s -- --kiosk 1"):
#   --kiosk 1|2|all   an arcade cabinet for the public: also start the game when this user
#                     logs in, for one pad, two pads or every play mode. "--kiosk off" undoes it.
#   --no-updates      don't update by itself (it does otherwise). Settings > Updates changes it later
#   --zip             use the zip, also where the .deb would work (no password needed)
#   --version TAG     a given release (e.g. 20270105_0907) instead of the latest
#   --no-presets      without the visualizer's MilkDrop animations (32 MB, 130 MB on the disk)
#   Batocera only:    --no-songs, see packaging/batocera/install.sh
#
# Nothing here touches your songs, scores or settings.
#
# Plain sh on purpose: "| sh" works too. main() runs from the last line, so a download
# that breaks off halfway does nothing.
set -eu

REPO="leecyrille/StepStream"
RAW="https://raw.githubusercontent.com/$REPO/main"
HELP="https://github.com/$REPO/issues"

say() { printf '%s\n' "$*"; }
die() {
    printf '\nStepStream was not installed: %s\n' "$*" >&2
    exit 1
}
have() { command -v "$1" >/dev/null 2>&1; }

fetch() { # url file
    if have curl; then
        curl -fL --retry 3 --progress-bar -o "$2" "$1"
    elif have wget; then
        wget -q --show-progress -O "$2" "$1" 2>/dev/null || wget -O "$2" "$1"
    else
        die "it needs curl or wget to download. Install one of them and try again."
    fi
}

# Runs a command as root: directly, or with sudo (its password prompt reads the
# terminal, so it works when this script is piped in).
as_root() {
    if [ "$(id -u)" = 0 ]; then
        "$@"
    elif have sudo; then
        sudo "$@"
    else
        die "it needs sudo to install the package. Try again with \"--zip\", which needs no password."
    fi
}

# "2.39" of glibc, or nothing (musl and others).
glibc() { getconf GNU_LIBC_VERSION 2>/dev/null | sed -n 's/^glibc //p'; }

at_least() { # have want, as major.minor
    [ "${1%%.*}" -gt "${2%%.*}" ] ||
        { [ "${1%%.*}" -eq "${2%%.*}" ] && [ "$(minor "$1")" -ge "$(minor "$2")" ]; }
}
minor() { m="${1#*.}"; printf '%s' "${m%%[!0-9]*}"; }

check_sum() { # file name
    fetch "$base/SHA256SUMS.txt" "$tmp/sums" 2>/dev/null || die "the checksums didn't download. Try again."
    want="$(sed -n "s/^\([0-9a-f]\{64\}\) [ *]$2\$/\1/p" "$tmp/sums")"
    got="$(sha256sum "$1" | cut -d' ' -f1)"
    [ -n "$want" ] || die "the release has no checksum for $2."
    [ "$want" = "$got" ] || die "$2 arrived damaged. Try again."
}

download() { # name
    say "Downloading $1..."
    fetch "$base/$1" "$tmp/$1" || return 1
    check_sum "$tmp/$1" "$1"
}

install_deb() {
    download "StepStream-linux-$arch.deb" || return 1
    # apt reads local files as its own user; let it into the folder.
    chmod 755 "$tmp"
    chmod 644 "$tmp/StepStream-linux-$arch.deb"
    say "Installing. If it asks for a password, it's the one you log in with. Nothing shows while you type it."
    # A fresh system may have no package lists yet.
    as_root env DEBIAN_FRONTEND=noninteractive apt-get install -y "$tmp/StepStream-linux-$arch.deb" || {
        as_root apt-get update
        as_root env DEBIAN_FRONTEND=noninteractive apt-get install -y "$tmp/StepStream-linux-$arch.deb"
    } || die "apt couldn't install the package. The lines above say why."
    game=/usr/bin/stepstream
}

install_zip() {
    have unzip || have python3 || die "it needs unzip. Install it and try again."
    download "StepStream-linux-$arch.zip" || die "the download failed. Check the internet connection and try again."
    if have unzip; then
        unzip -q "$tmp/StepStream-linux-$arch.zip" -d "$tmp/unzipped"
    else
        python3 -I -m zipfile -e "$tmp/StepStream-linux-$arch.zip" "$tmp/unzipped"
    fi
    dir="${XDG_DATA_HOME:-$HOME/.local/share}/StepStream"
    mkdir -p "$dir"
    chmod +x "$tmp/unzipped/STEPcraft"/stepcraft* "$tmp/unzipped/STEPcraft/StepStream "*
    # Over an older version file by file: song packs put in its folder stay.
    cp -R --remove-destination "$tmp/unzipped/STEPcraft/." "$dir/"
    game="$dir/stepcraft"
    "$game" shortcuts >/dev/null || say "The menu entries couldn't be made. Start the game with: $game --unlocked"
}

# Starts the kiosk when this user logs in (the freedesktop autostart folder,
# which GNOME, Cinnamon, KDE, Xfce, MATE and the Raspberry Pi desktop read).
set_kiosk() {
    auto="${XDG_CONFIG_HOME:-$HOME/.config}/autostart"
    file="$auto/stepstream-kiosk.desktop"
    case "$kiosk" in
        off)
            rm -f "$file"
            say "StepStream no longer starts by itself."
            return
            ;;
        all) flags="--kiosk" ;;
        *) flags="--kiosk --pads=$kiosk" ;;
    esac
    mkdir -p "$auto"
    cat >"$file" <<DESKTOP
[Desktop Entry]
Type=Application
Name=StepStream Kiosk
Exec="$game" $flags
Terminal=false
DESKTOP
}

# Switches automatic updates off in the game's settings, which fill in the rest
# by themselves when they aren't there yet.
no_updates() { # config folder
    file="$1/settings.toml"
    if [ ! -f "$file" ]; then
        mkdir -p "$1"
        printf '[update]\nmode = "off"\n' >"$file"
    else
        sed '/^\[update\]/,/^\[[^u]/s/^mode = .*/mode = "off"/' "$file" >"$tmp/settings" &&
            cat "$tmp/settings" >"$file"
    fi
}

# The visualizer's animations come with the game. Anything that goes wrong here
# is put right by the game, which gets them on its first start.
get_presets() { # config folder
    if [ "$presets" = 0 ]; then
        mkdir -p "$1"
        printf '{ "by_itself": false }\n' >"$1/visualizer-presets.json"
    elif [ "$(id -u)" != 0 ]; then
        say "Downloading the animations for the visualizer (32 MB)..."
        "$game" get-presets 2>/dev/null || say "They didn't download now. The game gets them when it starts."
    fi
}

say_updates() {
    if [ "$updates" = 1 ]; then
        say "It keeps itself up to date. Settings > Updates in the game changes that."
    else
        say "It won't update by itself. Settings > Updates in the game changes that."
    fi
}

main() {
    kiosk=""
    updates=1
    zip=0
    version=""
    presets=1
    bato=""
    while [ $# -gt 0 ]; do
        case "$1" in
            --kiosk)
                kiosk="${2:-}"
                case "$kiosk" in 1 | 2 | all | off) ;; *) die "--kiosk needs 1, 2, all or off." ;; esac
                shift
                ;;
            --no-updates) updates=0 ;;
            --zip) zip=1 ;;
            --version)
                version="${2:-}"
                [ -n "$version" ] || die "--version needs a release, such as 20270105_0907."
                shift
                ;;
            --no-songs) bato="$bato $1" ;;
            --no-presets)
                presets=0
                bato="$bato $1"
                ;;
            -h | --help)
                say "Installs StepStream. Options: --kiosk 1|2|all|off, --no-updates, --no-presets, --zip, --version TAG."
                say "Batocera only: --no-songs."
                exit 0
                ;;
            *) die "unknown option $1" ;;
        esac
        shift
    done

    [ "$(uname -s)" = Linux ] || die "this is for Linux. For Windows, see https://stepstreamgame.com"

    if [ -n "${STEPCRAFT_BASE_URL:-}" ]; then
        base="$STEPCRAFT_BASE_URL" # testing: a folder of release files (file:// works)
    elif [ -n "$version" ]; then
        # Release 20270105_0907 has the tag 20270105.0907.
        base="https://github.com/$REPO/releases/download/$(printf '%s' "$version" | tr _ .)"
    else
        base="https://github.com/$REPO/releases/latest/download"
    fi
    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT

    if [ -d /userdata/roms ] && have batocera-version; then
        say "This is Batocera: installing into Ports."
        fetch "${STEPCRAFT_RAW_URL:-$RAW}/packaging/batocera/install.sh" "$tmp/batocera.sh"
        [ -z "$version" ] || bato="$bato --version $version"
        # shellcheck disable=SC2086 # the options are separate words
        bash "$tmp/batocera.sh" $bato
        [ "$updates" = 1 ] || no_updates /userdata/system/configs/stepcraft
        say_updates
        [ -z "$kiosk" ] || say "For a kiosk on Batocera: hold the South button on \"StepStream (Kiosk ...)\" in Ports, then Advanced game options > Launch at start."
        return
    fi

    # A Raspberry Pi can run a 64-bit kernel under a 32-bit system: ask the system.
    bits="$(getconf LONG_BIT 2>/dev/null || echo 64)"
    case "$(uname -m)" in
        x86_64 | amd64) arch=x64 ;;
        aarch64 | arm64) arch=arm64 ;;
        *) bits=32 ;;
    esac
    [ "$bits" = 64 ] || die "it needs a 64-bit system, and this one is 32-bit.
On a Raspberry Pi 4 or 5, install Raspberry Pi OS (64-bit) or Batocera. RetroPie's own image is 32-bit."
    libc="$(glibc)"
    [ -n "$libc" ] || die "this Linux has no glibc (Alpine and a few others), which the game needs."
    at_least "$libc" 2.35 || die "this Linux is too old (glibc $libc, it needs 2.35).
It runs on Ubuntu 22.04, Linux Mint 21, Debian 12, Raspberry Pi OS from 2023, and newer ones."

    if [ "$zip" = 0 ] && have apt-get && have dpkg; then
        install_deb || {
            say "The package didn't download; trying the zip."
            install_zip
        }
    else
        [ "$(id -u)" != 0 ] || die "run it as the user who plays, without sudo."
        install_zip
    fi
    [ -z "$kiosk" ] || set_kiosk
    config="${STEPCRAFT_HOME:-${XDG_CONFIG_HOME:-$HOME/.config}/stepcraft}"
    [ "$updates" = 1 ] || no_updates "$config"
    get_presets "$config"

    say ""
    say "StepStream is installed. Find it in the applications menu, under Games."
    say_updates
    say "The first time, open Settings > Controls there to set up your pad or controls."
    case "$kiosk" in
        "" | off) ;;
        *)
            say ""
            say "Kiosk: it starts by itself when this user logs in. Turn on automatic login in the"
            say "system's settings (Users), so the cabinet goes straight to the game. Alt + F4 closes it."
            ;;
    esac
    say "Something not right? Tell us: $HELP"
}

main "$@"
