#!/usr/bin/env bash
# Builds the card image for a Raspberry Pi 4: flash it, switch on, StepStream
# (docs/PI-IMAGE.md).
#
#   packaging/pi-image/build.sh StepStream-linux-arm64.deb out/
#
# Needs root on an arm64 Debian 13, or a container of it with --privileged:
#   docker run --rm --privileged -v "$PWD:/w" -w /w debian:trixie packaging/pi-image/build.sh ...
# Writes out/StepStream-pi4.img.xz, packages.txt with what is in it, and test/ with a
# kernel for trying the image in QEMU.
set -euo pipefail
umask 022
deb=$(realpath "${1:?the arm64 .deb}")
mkdir -p "${2:?output folder}"
out=$(realpath "$2")
here=$(cd "$(dirname "$0")" && pwd)
# The same number on every card, so the start file knows its partitions.
disk_id=53545031
label=${LABEL:-$(date -u +%Y%m%d)}

export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -qy --no-install-recommends mmdebstrap squashfs-tools mtools dosfstools fdisk \
  xz-utils curl ca-certificates gpg gpgv file

# A new empty folder each time, so nothing old has to be cleared away first.
work=$(mktemp -d /var/tmp/pi-image.XXXXXX)
chmod 755 "$work"
root="$work/root"

# ---- Raspberry Pi's own packages: the kernel, the firmware and their Mesa ----
key="$work/raspberrypi.gpg"
curl -fsSL https://archive.raspberrypi.com/debian/raspberrypi.gpg.key | gpg --dearmor >"$key"
gpg --show-keys --with-colons "$key" | grep -q '^fpr:::::::::CF8A1AF502A2AA2D763BAE7E82B129927FA3303E:' ||
  { echo "that isn't Raspberry Pi's key" >&2; exit 1; }
cat >"$work/sources.list" <<S
deb [signed-by=/usr/share/keyrings/debian-archive-keyring.gpg] http://deb.debian.org/debian trixie main non-free-firmware
deb [signed-by=/usr/share/keyrings/debian-archive-keyring.gpg] http://deb.debian.org/debian trixie-updates main non-free-firmware
deb [signed-by=/usr/share/keyrings/debian-archive-keyring.gpg] http://deb.debian.org/debian-security trixie-security main non-free-firmware
deb [signed-by=$key] http://archive.raspberrypi.com/debian trixie main
S

packages=(
  # the system
  systemd systemd-sysv systemd-resolved systemd-timesyncd libpam-systemd udev dbus kmod
  initramfs-tools busybox zstd util-linux fdisk e2fsprogs dosfstools procps
  linux-image-rpi-v8 raspi-firmware
  # network
  iproute2 wpasupplicant iw rfkill wireless-regdb firmware-brcm80211 ca-certificates curl
  cifs-utils smbclient ksmbd-tools dropbear-bin libnss-resolve
  # controllers: Bluetooth, and what unpacks the firmware of Microsoft's dongle
  bluez bluez-firmware firmware-realtek cabextract
  # picture and sound
  cage wlr-randr mesa-vulkan-drivers libvulkan1 libgl1-mesa-dri libegl1 libegl-mesa0 libgles2 libgl1
  libgbm1 xkb-data libasound2t64 alsa-utils ffmpeg
)
list=$(IFS=,; echo "${packages[*]}")
# The licences stay (doc/*/copyright); manuals and translations don't.
mmdebstrap --mode=root --variant=minbase --include="$list" \
  --dpkgopt='path-exclude=/usr/share/man/*' --dpkgopt='path-exclude=/usr/share/locale/*' \
  --dpkgopt='path-exclude=/usr/share/doc/*' --dpkgopt='path-include=/usr/share/doc/*/copyright' \
  --dpkgopt='path-exclude=/usr/share/info/*' --dpkgopt='path-exclude=/usr/share/lintian/*' \
  --aptopt='Acquire::Retries "5"' \
  trixie "$root" "$work/sources.list"

run() { chroot "$root" /usr/bin/env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin HOME=/root DEBIAN_FRONTEND=noninteractive "$@"; }
mounted=()
mount_in() { mount --bind "/$2" "$1/$2"; mounted=("$1/$2" "${mounted[@]}"); }
let_go() { for m in "${mounted[@]}"; do umount -l "$m" || true; done; mounted=(); }
trap let_go EXIT
for d in proc dev sys; do mount_in "$root" $d; done

# The system knows where its packages came from, with the key at a place of its own.
install -m 644 "$key" "$root/usr/share/keyrings/raspberrypi-build.gpg"
sed "s#$key#/usr/share/keyrings/raspberrypi-build.gpg#" "$work/sources.list" >"$root/etc/apt/sources.list"
rm -f "$root"/etc/apt/sources.list.d/*

# ---- StepStream, and how the system starts it ----------------------------------
cp "$deb" "$root/opt/stepstream.deb"
run dpkg -i /opt/stepstream.deb
rm "$root/opt/stepstream.deb"
cp -R "$here/root/." "$root/"
install -m 755 "$here/initramfs/hooks/stepstream" "$root/etc/initramfs-tools/hooks/"
install -m 644 "$here/initramfs/scripts/stepstream" "$root/etc/initramfs-tools/scripts/"
mkdir -p "$root/data" "$root/media/usb1" "$root/media/usb2"
echo stepstream >"$root/etc/hostname"
printf '127.0.0.1 localhost stepstream\n::1 localhost\n' >"$root/etc/hosts"
: >"$root/etc/machine-id"
: >"$root/etc/fstab"
ln -sf /usr/share/zoneinfo/UTC "$root/etc/localtime"
ln -sf ../run/systemd/resolve/stub-resolv.conf "$root/etc/resolv.conf"
# SSH's own keys, made when somebody first logs in, belong to this card.
rm -rf "${root:?}/etc/dropbear"
ln -s /data/system/dropbear "$root/etc/dropbear"
run passwd -q -l root
run systemctl -q enable stepstream stepstream-setup stepstream-zram stepstream-wifi stepstream-share \
  stepstream-ssh stepstream-bluetooth bluetooth systemd-networkd systemd-resolved systemd-timesyncd
run systemctl -q set-default multi-user.target
# Nothing that only costs time, memory or the card.
for unit in getty@tty1.service wpa_supplicant.service ksmbd.service systemd-networkd-wait-online.service \
  apt-daily.timer apt-daily-upgrade.timer dpkg-db-backup.timer e2scrub_all.timer e2scrub_reap.service \
  systemd-random-seed.service systemd-pcrlock-make-policy.service ldconfig.service alsa-restore.service alsa-state.service; do
  ln -sf /dev/null "$root/etc/systemd/system/$unit"
done

# ---- controller drivers that Linux doesn't bring ---------------------------------
# Built here for the Pi's kernel from the sources in Debian's packages (docs/PI-IMAGE.md, "Controllers"): xone for
# Microsoft's wireless dongle, xpadneo for Xbox controllers over Bluetooth.
kernel=$(basename "$(ls -d "$root"/lib/modules/*-v8)")
dev="$work/dev"
let_go
cp -a "$root" "$dev"
for d in proc dev sys; do mount_in "$dev" $d; done
rm "$dev/etc/resolv.conf"
cp /etc/resolv.conf "$dev/etc/"
forky="[signed-by=/usr/share/keyrings/debian-archive-keyring.gpg] http://deb.debian.org/debian forky main"
echo "deb $forky" >"$dev/etc/apt/sources.list.d/forky.list"
printf 'Package: *\nPin: release n=forky\nPin-Priority: 1\n' >"$dev/etc/apt/preferences.d/forky"
chroot "$dev" apt-get update -q
chroot "$dev" apt-get install -qy --no-install-recommends "linux-headers-$kernel" make binutils >/dev/null
mkdir "$dev/opt/drivers"
chroot "$dev" sh -c 'cd /opt/drivers && apt-get -q download xone-dkms/forky xpadneo-dkms/forky &&
  for p in *.deb; do dpkg-deb -x "$p" .; dpkg-deb -f "$p" Package Version; done' | tee "$work/drivers.txt"
new="$root/lib/modules/$kernel/updates"
mkdir -p "$new"
for src in "$dev"/opt/drivers/usr/src/xone-*/Kbuild "$dev"/opt/drivers/usr/src/hid-xpadneo-*/src/Makefile; do
  src=$(dirname "$src")
  echo "== building ${src#"$dev/opt/drivers/usr/src/"}"
  chroot "$dev" make -s -C "/lib/modules/$kernel/build" "M=${src#"$dev"}" -j "$(nproc)" modules
  cp "$src"/*.ko "$new/"
done
# xone wants to take over cables too, and would put xpad out of work, which every Xbox 360 controller and
# arcade encoder needs. So it only gets the dongle. Headsets would be sound cards that nobody asked for.
rm "$new/xone_wired.ko" "$new/xone_gip_headset.ko"
cp -R "$dev"/opt/drivers/usr/lib/udev/rules.d/*xpadneo* "$root/usr/lib/udev/rules.d/"
run depmod -a "$kernel"
for m in hid_xpadneo xone_dongle xone_gip_gamepad; do run modinfo -k "$kernel" "$m" | grep -E '^(filename|version|firmware|alias|depends)'; done
# The names of the files that the dongle's driver asks for (usr/lib/stepstream/xbox-dongle).
grep -a -o 'xone_dongle[a-z0-9_%]*\.bin' "$new/xone_dongle.ko"
let_go
for d in proc dev sys; do mount_in "$root" $d; done

# ---- the start files -------------------------------------------------------------
echo "kernel $kernel"
grep -E 'CONFIG_(SQUASHFS|SQUASHFS_ZSTD|OVERLAY_FS|BLK_DEV_LOOP|VFAT_FS|EXT4_FS|SMB_SERVER|ZRAM|EXFAT_FS|NTFS3_FS|CIFS|DRM_VKMS|VIRTIO_BLK|DRM_VIRTIO_GPU)=' \
  "$root/boot/config-$kernel" || true
# What the network share and USB sticks load while the system runs has to be there.
# The same for the power button and the controllers that aren't plain USB ones.
for m in ksmbd cmac hmac ecb ccm gcm exfat ntfs3 cifs zram gpio_keys xpad hid_playstation hid_sony hid_nintendo; do
  run modprobe -S "$kernel" --show-depends "$m" >/dev/null || { echo "the Pi's kernel has no $m"; exit 1; }
done
# Shared folders need these to sign and encrypt, and load them by these names (or they are built in).
for m in ghash ctr gcm ccm cmac ecb aes; do
  found=$(run modprobe -S "$kernel" --resolve-alias "crypto-$m" | tr '\n' ' ' || true)
  [ -n "$found" ] || found=$(grep -aE "crypto[-_]$m\b" "$root/lib/modules/$kernel/modules.builtin.modinfo" -zm1 | tr -d '\0') ||
    { echo "the Pi's kernel has no crypto-$m"; grep -E "CRYPTO_(LIB_)?(GHASH|GCM|CTR|CCM|CMAC|ECB|AES)" "$root/boot/config-$kernel"; }
  echo "crypto-$m: $found"
done
sed -i 's/^MODULES=.*/MODULES=list/; s/^COMPRESS=.*/COMPRESS=zstd/; s/^BUSYBOX=.*/BUSYBOX=y/' "$root/etc/initramfs-tools/initramfs.conf"
run mkinitramfs -o /opt/initramfs "$kernel"
card="$work/card"
system="systems/$label"
mkdir -p "$card/$system/overlays" "$card/licences"
mv "$root/opt/initramfs" "$card/$system/initramfs8"
cp "$root/boot/vmlinuz-$kernel" "$card/$system/kernel8.img"
dtbs="$root/usr/lib/linux-image-$kernel"
cp "$dtbs"/broadcom/bcm2711-*.dtb "$card/$system/"
# The README tells the firmware that the overlays belong to this system.
cp "$dtbs"/overlays/README "$dtbs"/overlays/overlay_map.dtb "$dtbs"/overlays/vc4-kms-v3d*.dtbo \
  "$dtbs"/overlays/dwc2.dtbo "$dtbs"/overlays/disable-*.dtbo "$dtbs"/overlays/gpio-*.dtbo "$card/$system/overlays/"
echo "== what Raspberry Pi says about the power button (card/config.txt)"
sed -n '/^Name: *gpio-shutdown$/,/^Name: *h/p' "$dtbs/overlays/README"
fw="$root/usr/lib/raspi-firmware"
cp "$fw"/start4.elf "$fw"/start4cd.elf "$fw"/fixup4.dat "$fw"/fixup4cd.dat "$card/"
cp "$root/usr/share/doc/raspi-firmware/copyright" "$card/licences/raspberry-pi-firmware.txt"
for p in xone xpadneo; do cp "$dev/opt/drivers/usr/share/doc/$p-dkms/copyright" "$card/licences/$p.txt"; done
sed "s#@PREFIX@#$system/#" "$here/card/config.txt" >"$card/config.txt"
echo "boot=stepstream root=PARTUUID=$disk_id-01 stepstream.system=$system firmware_class.path=/data/system/firmware quiet loglevel=3 logo.nologo vt.global_cursor_default=0 consoleblank=0 panic=10" \
  >"$card/$system/cmdline.txt"
# Filled up to 4096 bytes with empty lines: the card maker writes a person's Wi-Fi into the finished image.
sed 's/$/\r/' "$here/card/stepstream.txt" >"$card/stepstream.txt"
room=$((4096 - $(stat -c %s "$card/stepstream.txt")))
[ "$room" -gt 1500 ]
printf '%*s' "$room" '' | tr ' ' '\n' >>"$card/stepstream.txt"

# ---- a kernel for QEMU, whose screen and disks the Pi's kernel doesn't know -----------
if [ "${TEST_KERNEL:-1}" = 1 ]; then
  let_go
  copy="$work/test"
  cp -a "$root" "$copy"
  for d in proc dev sys; do mount_in "$copy" $d; done
  rm "$copy/etc/resolv.conf"
  cp /etc/resolv.conf "$copy/etc/"
  # All of them by name: the card holds the Pi kernel's modules only, so nothing can be loaded later. The
  # second line is what the network share signs and encrypts with.
  printf '%s\n' virtio_blk virtio_pci virtio_mmio virtio_net virtio_gpu virtio_input hid_generic usbhid \
    xhci_pci usb_storage uas sd_mod evdev snd_hda_intel snd_hda_codec_generic zram exfat ksmbd \
    cmac hmac md5 sha256_generic sha512_generic aes_generic ecb ctr gcm ccm cifs nls_utf8 gpio_pl061 gpio_keys \
    ghash-generic ctr seqiv bluetooth ecdh_generic rfcomm hidp uhid \
    >>"$copy/etc/initramfs-tools/modules"
  chroot "$copy" apt-get update -q
  chroot "$copy" apt-get install -qy --no-install-recommends linux-image-arm64
  generic=$(basename "$(ls -d "$copy"/lib/modules/*-arm64)")
  chroot "$copy" mkinitramfs -o /opt/initrd "$generic"
  while read -r m; do
    chroot "$copy" modprobe -S "$generic" --show-depends "$m" >/dev/null 2>&1 || echo "the test kernel has no $m"
  done < <(grep -v '^#' "$copy/etc/initramfs-tools/modules" | grep .)
  mkdir -p "$out/test"
  cp "$copy/opt/initrd" "$out/test/initrd"
  # Makes pretend Bluetooth controllers. Debian leaves the driver for them out. The source is
  # Raspberry Pi's, a little newer than this kernel.
  chroot "$copy" apt-get install -qy --no-install-recommends "linux-headers-$generic" linux-source make binutils >/dev/null
  chroot "$copy" sh -c "mkdir /opt/vhci && cd /opt/vhci && tar xf /usr/src/linux-source-*.tar.xz --strip-components=3 --wildcards '*/drivers/bluetooth/hci_vhci.c' &&
    sed -i -E 's/hci_set_quirk\\(hdev, (\w+)\\)/set_bit(\1, \&hdev->quirks)/' hci_vhci.c &&
    echo 'obj-m := hci_vhci.o' >Makefile && make -s -C /lib/modules/$generic/build M=/opt/vhci modules"
  cp "$copy/opt/vhci/hci_vhci.ko" "$out/test/"
  chroot "$copy" sh -c 'cd /opt && apt-get -q download bluez-test-tools && dpkg-deb -x bluez-test-tools*.deb bt'
  cp "$copy/opt/bt/usr/bin/btvirt" "$out/test/btvirt"
  # For what loads by itself on a Pi.
  (cd "$copy/usr" && find lib/modules/"$generic" -name 'modules.*' -o -path '*/crypto/*.ko*' -o -path '*/bluetooth/*.ko*' |
    tar czf "$out/test/modules.tgz" -T -)
  cp "$copy/boot/vmlinuz-$generic" "$out/test/vmlinuz"
fi
let_go

# ---- what is in it ---------------------------------------------------------------
# For the licences: every package with its source, which Debian and Raspberry Pi keep.
run dpkg-query -W -f '${Package} ${Version} ${source:Package} ${source:Version} ${Installed-Size}\n' | sort >"$out/packages.txt"
# The two drivers built above, as source packages of Debian.
paste -d' ' - - <"$work/drivers.txt" | sed 's/Package: //; s/Version: //; s/$/ (built for this kernel)/' >>"$out/packages.txt"
cp "$out/packages.txt" "$here/card/LICENCES.txt" "$card/licences/"
echo "== biggest packages, MB"
sort -k5 -rn "$out/packages.txt" | sed -n 1,45p | awk '{printf "%d %s, ", $5/1024, $1}'
echo
echo "== biggest parts, MB"
du -xm --max-depth=4 "$root" | sort -rn | sed -n 1,12p
# Left out: the start files that are on the card already, what apt and the install leave behind, and the Vulkan
# drivers for graphics a Pi doesn't have (the software one stays, for QEMU).
drop=()
for so in "$root"/usr/lib/aarch64-linux-gnu/libvulkan_*.so "$root"/usr/share/vulkan/icd.d/*.json; do
  case "${so##*/}" in libvulkan_broadcom.so | libvulkan_lvp.so | broadcom_icd* | lvp_icd*) ;; *) drop+=("${so#"$root"/}") ;; esac
done
echo "drivers left out: ${drop[*]##*/}"
mksquashfs "$root" "$card/$system/system.img" -comp zstd -Xcompression-level 19 -b 128K \
  -noappend -quiet -no-progress -wildcards \
  -e 'boot/*' 'usr/lib/linux-image-*' usr/lib/raspi-firmware 'var/cache/apt/*' 'var/lib/apt/lists/*' \
  'var/log/*' 'tmp/*' 'var/cache/debconf/*-old' "${drop[@]}"
du -sm "$card/$system"/* "$card"/*

# ---- the card ----------------------------------------------------------------------
# Room for a second system beside the first, for updates.
mb=$(du -sm "$card/$system" | cut -f1)
part=$(((mb * 2 + 128 + 63) / 64 * 64))
img="$out/StepStream-pi4.img"
fat="$work/fat.img"
truncate -s 0 "$img"
truncate -s "$((part + 4))M" "$img"
sfdisk -q "$img" <<P
label: dos
label-id: 0x$disk_id
start=8192, size=$((part * 2048)), type=c, bootable
P
truncate -s "${part}M" "$fat"
mkfs.vfat -F 32 -n STEPSTREAM "$fat" >/dev/null
MTOOLS_SKIP_CHECK=1 mcopy -s -i "$fat" "$card"/* ::/
dd if="$fat" of="$img" bs=4M seek=1 conv=notrunc,sparse status=none
xz -T0 -5 -k -f "$img"
(cd "$out" && sha256sum StepStream-pi4.img.xz >StepStream-pi4.img.xz.sha256)
ls -l "$out"
echo "left behind: $work"
