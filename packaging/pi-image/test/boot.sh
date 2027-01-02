#!/usr/bin/env bash
# Tries the finished image in QEMU, without a Raspberry Pi (docs/PI-IMAGE.md):
#
#   packaging/pi-image/test/boot.sh out/ pi       the Pi's own kernel on QEMU's Raspberry Pi 4. It has no
#                                                 graphics and no USB there, so this ends before the game.
#   packaging/pi-image/test/boot.sh out/ game     the same card with Debian's kernel on QEMU's own computer with
#                                                 1 GB: up to the game's picture, a USB stick with a song, then
#                                                 the power goes out and it starts again.
#
# Writes out/test/*.log and *.jpg. Slow: everything is emulated.
set -euo pipefail
out=$(realpath "${1:?the folder with the image}")
what=${2:?pi or game}
t="$out/test"
img="$out/StepStream-pi4.img"
fat="$img@@4M"
export MTOOLS_SKIP_CHECK=1
apt-get install -qy --no-install-recommends qemu-system-arm qemu-efi-aarch64 mtools dosfstools fdisk imagemagick socat e2fsprogs \
  device-tree-compiler xz-utils >/dev/null 2>&1
[ -e "$img" ] || xz -dk "$img.xz"
mkdir -p "$t"

disk="$t/$what.img"
cp --sparse=always "$img" "$disk"
truncate -s 4G "$disk" # a small card; QEMU wants a power of two
system=$(mcopy -n -i "$fat" ::/config.txt - | sed -n 's/^os_prefix=//p')
cmdline=$(mcopy -n -i "$fat" "::/${system}cmdline.txt" - | sed 's/ quiet loglevel=3//')
console="systemd.journald.forward_to_console=1 systemd.show_status=1"

if [ "$what" = pi ]; then
  for f in kernel8.img initramfs8 bcm2711-rpi-4-b.dtb; do mcopy -n -i "$fat" "::/$system$f" "$t/$f"; done
  # Bluetooth sits on the serial port that QEMU shows, and hides it from us.
  for node in $(fdtget -l "$t/bcm2711-rpi-4-b.dtb" /soc | grep '^serial@7e201000'); do
    fdtput -r "$t/bcm2711-rpi-4-b.dtb" "/soc/$node/bluetooth" || true
  done
  timeout "${SECONDS_PI:-420}" qemu-system-aarch64 -M raspi4b -kernel "$t/kernel8.img" -initrd "$t/initramfs8" \
    -dtb "$t/bcm2711-rpi-4-b.dtb" -append "earlycon=pl011,mmio32,0xfe201000 keep_bootcon ignore_loglevel console=ttyAMA1,115200 $cmdline $console systemd.journald.forward_to_kmsg=1" \
    -drive "file=$disk,if=sd,format=raw" -display none -serial "file:$t/pi.log" -serial "file:$t/pi-2.log" -monitor none || true
  cat "$t/pi-2.log" >>"$t/pi.log"
  echo "== how the start went"
  grep -aE "Run /init|stepstream: |EXT4-fs|Started stepstream.service|Failed to start|setup\[|KMS device" "$t/pi.log" | head -n 40
  grep -aq "first start: using the rest of the card" "$t/pi.log"
  exit
fi

# A USB stick with a song pack on it.
stick="$t/stick.img"
truncate -s 64M "$stick"
mkfs.vfat -F 32 -n MYSONGS "$stick" >/dev/null
if [ -d "$t/stick" ]; then mcopy -s -i "$stick" "$t/stick"/* ::/; fi
# What its owner wrote into stepstream.txt.
mcopy -n -i "$fat" ::/stepstream.txt "$t/stepstream.txt"
sed -i 's/^pads=all/pads=1/; s/^share_password=/share_password=arrows/; s/^ssh_password=/ssh_password=arrows/' "$t/stepstream.txt"
mcopy -o -i "$disk@@4M" "$t/stepstream.txt" ::/stepstream.txt

boot() { # name seconds
  rm -f "$t/monitor"
  qemu-system-aarch64 -M virt -cpu cortex-a72 -accel tcg,thread=multi -smp 4 -m 1024 \
    -kernel "$t/vmlinuz" -initrd "$t/initrd" \
    -append "console=ttyAMA0 $cmdline $console systemd.setenv=WLR_RENDERER=pixman systemd.setenv=STEPCRAFT_LOG_STDERR=1" \
    -drive "file=$disk,if=none,id=card,format=raw,cache=writethrough" -device virtio-blk-pci,drive=card \
    -device virtio-gpu-pci,xres=1280,yres=720 -device qemu-xhci -device usb-kbd \
    -drive "file=$stick,if=none,id=stick,format=raw" -device usb-storage,drive=stick,removable=on \
    -audiodev none,id=a -device intel-hda -device hda-duplex,audiodev=a \
    -netdev user,id=n,hostfwd=tcp::2222-:22,hostfwd=tcp::4450-:445 -device virtio-net-pci,netdev=n,romfile= \
    -display none -serial "file:$t/$1.log" -monitor "unix:$t/monitor,server,nowait" &
  pid=$!
  local s=0
  while [ "$s" -lt "$2" ] && kill -0 "$pid" 2>/dev/null; do
    sleep 30
    s=$((s + 30))
    echo "screendump $t/shot.ppm" | socat - "unix-connect:$t/monitor" >/dev/null || true
    sleep 1
    [ -s "$t/shot.ppm" ] && convert "$t/shot.ppm" -resize 1280x720 -quality 80 "$t/$1-$(printf %03d $s).jpg"
    echo "$1: $s s, $(stat -c %s "$t/$1-$(printf %03d $s).jpg" 2>/dev/null || echo no) bytes of picture"
  done
  kill -0 "$pid" || { echo "QEMU stopped by itself"; exit 1; }
}

boot first "${SECONDS_GAME:-420}"
if [ -n "${IN_FIRST:-}" ]; then bash -c "$IN_FIRST" || true; fi
# The plug is pulled: no goodbye to the system.
kill -9 "$pid"
wait "$pid" 2>/dev/null || true
boot second "${SECONDS_AGAIN:-300}"
kill -9 "$pid"
wait "$pid" 2>/dev/null || true

# What is on the card now.
start=$(sfdisk -d "$disk" | sed -n 's/.*img2 : start= *\([0-9]*\).*/\1/p')
dd if="$disk" of="$t/data.img" bs=512 skip="$start" conv=sparse status=none
e2fsck -fp "$t/data.img" || echo "e2fsck: $?"
debugfs -R "ls -p /stepstream" "$t/data.img" 2>/dev/null
debugfs -R "cat /stepstream/logs/stepcraft.log" "$t/data.img" 2>/dev/null >"$t/game.log"
