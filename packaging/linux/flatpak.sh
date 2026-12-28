#!/usr/bin/env bash
# Builds the one-file Flatpak for Steam Deck, Bazzite, Fedora and others from a
# finished release zip (docs/SPEC.md "The .deb and the Flatpak"):
#
#   packaging/linux/flatpak.sh dist/StepStream-linux-x64.zip   -> dist/StepStream-linux-x64.flatpak
#
# Needs flatpak and unzip, and the runtime:
#   flatpak install --user flathub org.freedesktop.Platform//25.08
set -euo pipefail
umask 022

zip=$(realpath "${1:?release zip}")
cd "$(dirname "$0")/../.."
. packaging/linux/tree.sh
runtime=org.freedesktop.Platform
branch=25.08

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app="$stage/app"
# Nothing is compiled, so the runtime stands in for the SDK.
flatpak build-init "$app" "$id" "$runtime" "$runtime" "$branch"
tree "$zip" "$app/files/stepstream" "$app/files" flatpak
mkdir -p "$app/files/bin"
ln -s ../stepstream/stepcraft "$app/files/bin/stepstream"

# device=all: dance pads and encoders. The folders: song packs in the home folder, on
# other drives and on network shares.
flatpak build-finish "$app" --command=stepstream \
  --share=ipc --share=network \
  --socket=wayland --socket=fallback-x11 --socket=pulseaudio \
  --device=all --talk-name=org.freedesktop.ScreenSaver \
  --filesystem=home --filesystem=/run/media --filesystem=/media --filesystem=/mnt \
  --filesystem=xdg-run/gvfs --filesystem=xdg-run/gvfsd --talk-name='org.gtk.vfs.*'
flatpak build-export "$stage/repo" "$app" stable
out="${zip%.zip}.flatpak"
rm -f "$out"
# runtime-repo: where the installer finds the runtime when it's missing.
flatpak build-bundle "$stage/repo" "$out" "$id" stable \
  --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
ls -l "$out"
