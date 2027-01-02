#!/usr/bin/env bash
# Tries the finished image in QEMU, without a Raspberry Pi (docs/PI-IMAGE.md):
#
#   packaging/pi-image/test/boot.sh out/ pi       the Pi's own kernel on QEMU's Raspberry Pi 4. It has no
#                                                 graphics and no USB there, so this ends before the game.
#   packaging/pi-image/test/boot.sh out/ game     the same card with Debian's kernel on QEMU's own computer with
#                                                 1 GB: up to the game's picture, a USB stick with a song, then
#                                                 the power goes out, it starts again, and the power button
#                                                 switches it off.
#
# With out/made.img.gz, a card that the card maker wrote in Windows (card-maker.ps1), game starts that one.
# Writes out/test/*.log and *.jpg. Slow: everything is emulated.
set -euo pipefail
out=$(realpath "${1:?the folder with the image}")
what=${2:?pi or game}
t="$out/test"
img="$out/StepStream-pi4.img"
fat="$img@@4M"
export MTOOLS_SKIP_CHECK=1
apt-get install -qy --no-install-recommends qemu-system-arm qemu-efi-aarch64 mtools dosfstools fdisk imagemagick socat e2fsprogs \
  device-tree-compiler xz-utils smbclient samba sshpass openssh-client curl ca-certificates >/dev/null 2>&1
[ -e "$img" ] || xz -dk "$img.xz"
mkdir -p "$t"

disk="$t/$what.img"
made="$out/made.img.gz"
[ "$what" = game ] || made=
if [ -e "$made" ]; then gzip -dc "$made" | cp --sparse=always /dev/stdin "$disk"; else cp --sparse=always "$img" "$disk"; fi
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
    -dtb "$t/bcm2711-rpi-4-b.dtb" -append "earlycon=pl011,mmio32,0xfe201000 keep_bootcon ignore_loglevel console=ttyAMA1,115200 $cmdline $console systemd.journald.forward_to_kmsg=1 modules_load=xone_dongle,xone_gip_gamepad,hid_xpadneo" \
    -drive "file=$disk,if=sd,format=raw" -display none -serial "file:$t/pi.log" -serial "file:$t/pi-2.log" -monitor none || true
  cat "$t/pi-2.log" >>"$t/pi.log"
  echo "== how the start went"
  grep -aE "Run /init|stepstream: |EXT4-fs|Started stepstream.service|Failed to start|setup\[|KMS device" "$t/pi.log" -m 40
  echo "== the controller drivers that we build"
  grep -aiE "xone|xpadneo|Failed to (insert|find) module" "$t/pi.log" -m 20 || true
  grep -aq "first start: using the rest of the card" "$t/pi.log"
  grep -aq "registered new interface driver xone" "$t/pi.log"
  ! grep -aE "Failed to (insert|find) module" "$t/pi.log"
  exit
fi

# A USB stick with a song pack on it.
stick="$t/stick.img"
truncate -s 64M "$stick"
mkfs.vfat -F 32 -n MYSONGS "$stick" >/dev/null
song="$t/stick/From The Stick/Plugged In"
mkdir -p "$song"
{
  printf '#TITLE:Plugged In;\n#ARTIST:Nobody;\n#MUSIC:plugged-in.wav;\n#OFFSET:0;\n#BPMS:0=120;\n#NOTES:\n dance-single:\n :\n Easy:\n 3:\n 0:\n'
  for _ in $(seq 16); do printf '1000\n0100\n0010\n0001\n,\n'; done
  printf '1000\n0000\n0000\n0000\n;\n'
} >"$song/plugged-in.sm"
# 40 seconds of silence: the game hides songs without sound.
perl -e 'my $n = 44100 * 2 * 40; print "RIFF", pack("V", 36 + $n), "WAVEfmt ", pack("VvvVVvv", 16, 1, 1, 44100, 88200, 2, 16), "data", pack("V", $n), "\0" x $n' \
  >"$song/plugged-in.wav"
mcopy -s -i "$stick" "$t/stick"/* ::/
# What its owner wrote into stepstream.txt. The card maker has done that already.
if [ ! -e "$made" ]; then
  mcopy -n -i "$fat" ::/stepstream.txt "$t/stepstream.txt"
  sed -i 's/^pads=all/pads=1/; s/^share_password=/share_password=arrows/; s/^ssh_password=/ssh_password=arrows/' "$t/stepstream.txt"
  mcopy -o -i "$disk@@4M" "$t/stepstream.txt" ::/stepstream.txt
fi

# A computer with a shared song folder, as in a house with a NAS: one part for everybody, one with a password.
nas=/srv/nas # where a guest may read
mkdir -p "$nas/open/From The NAS" "$nas/locked/Packs/Locked Up"
cp -r "$song" "$nas/open/From The NAS/Over The Net"
sed -i 's/Plugged In/Over The Net/' "$nas/open/From The NAS/Over The Net/plugged-in.sm"
chmod -R a+rX "$nas"
systemctl stop smbd nmbd 2>/dev/null || true
id dancer >/dev/null 2>&1 || useradd -M dancer
printf 'let me in\nlet me in\n' | smbpasswd -s -a dancer
cat >"$t/smb.conf" <<S
[global]
  map to guest = bad user
  guest account = nobody
  log file = $t/samba.log
[songs]
  path = $nas/open
  guest ok = yes
  read only = yes
[locked]
  path = $nas/locked
  valid users = dancer
  read only = yes
S
smbd -D -s "$t/smb.conf"
on_pi() { sshpass -p arrows ssh -p 2222 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR root@127.0.0.1 "$@"; }
pi_game() { on_pi STEPCRAFT_HOME=/data/stepstream stepstream "$@"; }

boot() { # name seconds
  rm -f "$t/monitor"
  qemu-system-aarch64 -M virt -cpu cortex-a72 -accel tcg,thread=multi -smp 4 -m 1024 \
    -kernel "$t/vmlinuz" -initrd "$t/initrd" \
    -append "console=ttyAMA0 $cmdline $console systemd.setenv=WLR_RENDERER=pixman systemd.setenv=STEPCRAFT_LOG_STDERR=1 systemd.setenv=STEPSTREAM_ARGS=--songs=/run/stepstream/net/10.0.2.2/songs" \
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

boot first "${SECONDS_GAME:-240}"
echo "== the song folder over the network"
echo "from the network" >"$t/hello.txt"
smbclient //127.0.0.1/songs -p 4450 -U stepstream%arrows -c "put $t/hello.txt hello.txt; ls" || echo "no network share"
echo "== songs from a shared folder of another computer"
{
  pi_game network smb://10.0.2.2 || true
  pi_game network smb://10.0.2.2/songs || true
  pi_game network smb://10.0.2.2/locked || echo "no way in without the password"
  echo "let me in" | pi_game network smb://10.0.2.2/locked --sign-in dancer || true
} 2>&1 | tee "$t/nas.txt"
smbclient //127.0.0.1/songs -N -c ls || true
on_pi bash -s <<'P' 2>&1 | cut -c1-200 || true
grep -E '^(cifs|cmac|hmac|sha|md5|aes|ccm|gcm|ctr|ecb|nls|dns|hci|bluetooth)' /proc/modules | cut -d' ' -f1 | tr '\n' ' '
dmesg | grep -i cifs | tail -n 12
echo 7 >/proc/fs/cifs/cifsFYI
mkdir -p /tmp/m
for o in guest guest,nodfs guest,vers=2.1 guest,vers=3.0,iocharset=iso8859-1; do
  dmesg -C
  echo "== $o"
  mount -t cifs //10.0.2.2/songs /tmp/m -o "$o" && { ls /tmp/m; umount /tmp/m; } || dmesg | tail -n 14
done
echo 0 >/proc/fs/cifs/cifsFYI
P
echo "== a pretend Bluetooth controller"
# Two made-up radios in the same air: one is the Pi's, the other says it is a gamepad and lets itself be found.
on_pi 'cat >/tmp/btvirt && chmod +x /tmp/btvirt' <"$t/btvirt" || true
on_pi bash -s <<'P' 2>&1 | tee "$t/bluetooth.txt" || true
systemctl stop stepstream-bluetooth
systemd-run -q --unit=btvirt /tmp/btvirt -l2
sleep 8
ls -l /sys/class/bluetooth /dev/vhci
journalctl -b -u btvirt --no-pager | tail -n 10
ldd /tmp/btvirt | grep -i "not found"
bluetoothctl list </dev/null
pad=$(bluetoothctl list </dev/null | grep -v '\[default\]' | sed -n 's/.*Controller \([0-9A-F:]*\).*/\1/p' | head -n 1)
echo "the pad is $pad"
{ printf '%s\n' "select $pad" "system-alias Test Pad" "discoverable on" "pairable on"; sleep 90; echo quit; } | bluetoothctl --agent NoInputNoOutput >/tmp/pad.log 2>&1 &
sleep 4
for i in 0 1; do timeout 5 btmgmt --index $i info </dev/null | grep -E 'addr|class|name'; done
n=$(grep -il "$pad" /sys/class/bluetooth/hci*/address 2>/dev/null | sed 's/.*hci\([0-9]*\).*/\1/')
timeout 5 btmgmt --index "${n:-1}" class 5 8 </dev/null
timeout 80 /usr/lib/stepstream/bluetooth pair 45
echo "list:"
/usr/lib/stepstream/bluetooth list
bluetoothctl devices </dev/null
bluetoothctl info "$pad" </dev/null
tail -n 20 /tmp/pad.log
journalctl -b -u bluetooth --no-pager | tail -n 15
P
echo "== what the Xbox wireless adapters need from Microsoft is still there"
# Only asked for, not downloaded.
grep -o 'cab=[^ ]*' "$(dirname "$0")/../root/usr/lib/stepstream/xbox-dongle" | sed 's/^cab=//' | while read -r cab; do
  curl -sfIm 30 "https://catalog.s.download.windowsupdate.com/$cab" | grep -i '^content-length' || echo "gone: $cab"
done | tee "$t/adapters.txt"
sleep 10
# The plug is pulled: no goodbye to the system.
kill -9 "$pid"
wait "$pid" 2>/dev/null || true
boot second "${SECONDS_AGAIN:-180}"
# The power button. QEMU's computer has one that reaches Linux as the Pi's does (gpio-keys).
echo system_powerdown | socat - "unix-connect:$t/monitor" >/dev/null
off=0
while kill -0 "$pid" 2>/dev/null && [ "$off" -lt 90 ]; do sleep 1; off=$((off + 1)); done
echo "after the power button: $off s (90: it never went off)"
kill -9 "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

# What is on the card now.
start=$(sfdisk -d "$disk" | sed -n 's/.*img2 : start= *\([0-9]*\).*/\1/p')
dd if="$disk" of="$t/data.img" bs=512 skip="$start" conv=sparse status=none
dumpe2fs -h "$t/data.img" 2>/dev/null | grep -E "^Filesystem (features|state)" | tee "$t/state.txt"
e2fsck -fp "$t/data.img" || echo "e2fsck: $? (1: it put things right)"
on_card() { debugfs -R "cat $1" "$t/data.img" 2>/dev/null; }
on_card /stepstream/logs/stepcraft.log >"$t/game.log"

echo "== what has to be true"
bad=0
check() { if eval "$2"; then echo "ok   $1"; else echo "BAD  $1"; bad=1; fi; }
made() { grep -ac "making the part for songs" "$t/$1.log"; }
check "the first start makes the part for songs and scores" '[ "$(made first)" -ge 1 ]'
check "the second start leaves it alone" '[ "$(made second)" = 0 ]'
check "what came over the network before the power cut is still there" '[ "$(on_card /stepstream/Songs/hello.txt)" = "from the network" ]'
check "the power button switches it off" '[ "$off" -lt 90 ]'
check "switched off that way, the card is closed properly" '! grep -q needs_recovery "$t/state.txt"'
check "the card has a number of its own" '[ "$(on_card /system/machine-id | wc -c)" -ge 32 ]'
check "the game draws" 'grep -q "first frame" "$t/game.log"'
check "the game has sound" '! grep -q "no audio device" "$t/game.log"'
check "MilkDrop runs with 1 GB" 'grep -q "visualizer: projectM " "$t/game.log"'
check "the memory lasts" '! grep -aqiE "out of memory|oom-kill" "$t/first.log" "$t/second.log"'
check "the songs on the USB stick and on the other computer are in the game" 'grep -q "song scan: 40 songs" "$t/game.log"'
check "the other computer's shared folders are listed" 'grep -q "smb://10.0.2.2/locked" "$t/nas.txt"'
check "a shared folder opens as a guest" 'grep -q "^From The NAS" "$t/nas.txt"'
check "and another one with a name and password" 'grep -q "no way in without" "$t/nas.txt" && grep -q "^Packs" "$t/nas.txt"'
check "a Bluetooth controller pairs by itself" 'grep -q "^paired Test Pad" "$t/bluetooth.txt"'
check "and is still known after the power cut" 'debugfs -R "ls -p /system/bluetooth" "$t/data.img" 2>/dev/null | grep -qE "([0-9A-F]{2}:){5}"'
check "Microsoft has the files for all four wireless adapters" '[ "$(grep -ci "^content-length" "$t/adapters.txt")" = 4 ]'
exit $bad
