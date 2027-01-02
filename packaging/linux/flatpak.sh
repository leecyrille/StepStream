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

# What a software store shows before installing the file: name, description and icon. flatpak
# build-bundle puts these into the file's header when they are here (flatpak-builder would make them).
info="$app/files/share/app-info"
mkdir -p "$info/xmls"
for n in 64 128; do
  install -D -m 644 "packaging/linux/icons/$n.png" "$info/icons/flatpak/${n}x$n/$id.png"
done
python3 - "$app/files/share/metainfo/$id.metainfo.xml" "$id" "$runtime/x86_64/$branch" <<'PY' | gzip -n9 > "$info/xmls/$id.xml.gz"
import sys
import xml.etree.ElementTree as ET

path, id, runtime = sys.argv[1:]
app = ET.parse(path).getroot()
for size in ("64", "128"):
    icon = ET.SubElement(app, "icon", type="cached", width=size, height=size)
    icon.text = f"{id}.png"
categories = ET.SubElement(app, "categories")
for name in ("Game", "ArcadeGame"):
    ET.SubElement(categories, "category").text = name
for image in app.iter("image"):
    image.set("type", "source")
bundle = ET.SubElement(app, "bundle", type="flatpak", runtime=runtime)
bundle.text = f"app/{id}/x86_64/stable"
store = ET.Element("components", version="0.16", origin=id)
store.append(app)
ET.indent(store)
sys.stdout.write('<?xml version="1.0" encoding="UTF-8"?>\n' + ET.tostring(store, encoding="unicode") + "\n")
PY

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
