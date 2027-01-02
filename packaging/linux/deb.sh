#!/usr/bin/env bash
# Builds the .deb for Ubuntu, Linux Mint, Debian and Raspberry Pi OS from a
# finished release zip (docs/SPEC.md "The .deb and the Flatpak"):
#
#   packaging/linux/deb.sh dist/StepStream-linux-x64.zip     -> dist/StepStream-linux-x64.deb
#   packaging/linux/deb.sh dist/StepStream-linux-arm64.zip   -> dist/StepStream-linux-arm64.deb
#
# Needs dpkg-deb and unzip; no root.
set -euo pipefail
umask 022

zip=$(realpath "${1:?release zip}")
cd "$(dirname "$0")/../.."
. packaging/linux/tree.sh
case "$zip" in
  *-x64.zip) arch=amd64 ;;
  *-arm64.zip) arch=arm64 ;;
  *) echo "can't tell the processor from $zip" >&2; exit 1 ;;
esac

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
root="$stage/root"
mkdir -p "$root/DEBIAN" "$root/usr/bin" "$root/usr/share/doc/stepstream"
chmod 755 "$root"

tree "$zip" "$root/opt/stepstream" "$root/usr" deb
ln -s /opt/stepstream/stepcraft "$root/usr/bin/stepstream"
# Trackballs and spinners (docs/SPEC.md "Mouse"). The postinst makes the rule
# count for the mice that are already plugged in.
install -D -m 644 packaging/linux/70-stepstream-mice.rules \
  "$root/usr/lib/udev/rules.d/70-stepstream-mice.rules"
cat > "$root/DEBIAN/postinst" <<'POST'
#!/bin/sh
set -e
if [ "$1" = configure ] && command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload 2>/dev/null || true
    udevadm trigger --action=change --subsystem-match=input --property-match=ID_INPUT_MOUSE=1 2>/dev/null || true
fi
POST
chmod 755 "$root/DEBIAN/postinst"
cat > "$root/usr/share/doc/stepstream/copyright" <<'TXT'
StepStream is MIT licensed: /opt/stepstream/LICENSE. Other parts and libraries:
/opt/stepstream/NOTICE and THIRD-PARTY-LICENSES.txt. projectM is LGPL 2.1:
LICENSE-projectM.txt there. The songs have their own licence: LICENSE.txt in
/opt/stepstream/Songs/StepStream Song Pack.
TXT

# SDL and the graphics layer load most libraries when the game runs, so only
# glibc, ALSA and libgcc are hard needs. gvfs and gio: song folders on the network. Ubuntu 22.04 is the oldest that has them.
cat > "$root/DEBIAN/control" <<CTL
Package: stepstream
Version: $version
Architecture: $arch
Maintainer: PactoTech <noreply@stepstreamgame.com>
Section: games
Priority: optional
Homepage: https://stepstreamgame.com
Installed-Size: $(du -sk --apparent-size "$root" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, libasound2t64 | libasound2
Recommends: libvulkan1, mesa-vulkan-drivers, libegl1, libgl1, pipewire-alsa | libasound2-plugins, curl | wget, ca-certificates, gvfs-backends, gvfs-fuse, libglib2.0-bin
Suggests: ffmpeg
Description: Dance game for dance pads, controllers and keyboards
 StepStream is a clean dance game for one to four players. It comes with
 songs of its own and plays song packs made for StepMania, ITGmania and OutFox.
 It keeps itself up to date.
CTL
(cd "$root" && find opt usr -type f -print0 | sort -z | xargs -0 md5sum) > "$root/DEBIAN/md5sums"

out="${zip%.zip}.deb"
# xz: every supported release can read it.
dpkg-deb --root-owner-group -Zxz -b "$root" "$out"
