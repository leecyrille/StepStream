#!/usr/bin/env python3
"""Tries the released installers on real desktop systems, each in its own virtual machine.

    packaging/linux/test/vm.py mint27 out/

With a folder after that, the package comes from there instead of the newest release.
Downloads the system's official live image, starts it in QEMU, and then does what a person does there:
opens the downloaded package, clicks Install, finds StepStream in the menu, plays a song, removes it again and
installs it with the one command. Pictures, logs and report.txt land in out/. Needs Linux with KVM,
qemu-system-x86, tesseract-ocr, imagemagick, numpy, scipy and Pillow, 12 GB of memory and the image's size on the disk; root to
look into the image. Runs by .github/workflows/linux-vms.yml.

Buttons are found by reading the screen (tesseract), so no part of the system is changed for the test.
A serial console is the only extra: commands go in there, as the user who sits at the desktop.
batocera.py is the same for Batocera's kiosks.
"""
import csv
import functools
import io
import json
import os
import re
import socket
import subprocess
import sys
import threading
import time
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

import numpy as np
from PIL import Image, ImageOps
from scipy import ndimage

RELEASE = "https://github.com/leecyrille/StepStream/releases/latest/download/"
APP = "com.stepstreamgame.StepStream"
FEDORA = "https://dl.fedoraproject.org/pub/fedora/linux/releases/"
MINT = "https://mirrors.edge.kernel.org/linuxmint/stable/"
DEBIAN = "https://cdimage.debian.org/debian-cd/current-live/amd64/iso-hybrid/"
# image: a page and a pattern (the newest match), or a whole address.
SYSTEMS = {
    "mint27": dict(image=(MINT + "27/", r"linuxmint-[\d.]+-cinnamon-64bit\.iso"), user="mint", kind="deb"),
    "mint22": dict(image=(MINT + "22.3/", r"linuxmint-[\d.]+-cinnamon-64bit\.iso"), user="mint", kind="deb"),
    "debian-gnome": dict(image=(DEBIAN, r"debian-live-[\d.]+-amd64-gnome\.iso"), user="user", password="live", kind="deb"),
    "debian-kde": dict(image=(DEBIAN, r"debian-live-[\d.]+-amd64-kde\.iso"), user="user", password="live", kind="deb"),
    "fedora": dict(image=(FEDORA + "45/Workstation/x86_64/iso/", r"Fedora-Workstation-Live-[\w.-]+\.iso"), user="liveuser", kind="flatpak"),
    "fedora-kde": dict(image=(FEDORA + "45/KDE/x86_64/iso/", r"Fedora-KDE-Desktop-Live-[\w.-]+\.iso"), user="liveuser", kind="flatpak"),
    # The card's image for a Raspberry Pi, on QEMU's own Arm computer with Debian's kernel: a Pi's graphics can't
    # be emulated. Needs an Arm machine; without KVM there everything takes long.
    "pi-os": dict(image="https://downloads.raspberrypi.com/raspios_arm64_latest", user="player", password="arrows", kind="deb", slow=5),
    # Valve's repair image: it starts the desktop, without the Deck's Gaming Mode.
    "steamos": dict(image="https://steamdeck-images.steamos.cloud/recovery/steamdeck-repair-latest.img.bz2", user="deck", kind="flatpak"),
    "bazzite": dict(image="https://download.bazzite.gg/bazzite-stable-live-amd64.iso", user="liveuser", kind="flatpak"),
}


def sh(*cmd, **kw):
    return subprocess.run(cmd, check=True, text=True, capture_output=True, **kw).stdout


def serve(folder):
    handler = functools.partial(SimpleHTTPRequestHandler, directory=folder)
    ThreadingHTTPServer(("0.0.0.0", 8000), handler).serve_forever()


class VM:
    def __init__(self, name, out, local=None):
        self.local = local
        self.name, self.out, self.s = name, out, SYSTEMS[name]
        os.makedirs(out, exist_ok=True)
        self.n, self.results, self.buf = 0, [], ""
        self.slow = self.s.get("slow", 1)
        self.arch = "arm64" if self.name == "pi-os" else "x64"
        self.t0 = time.time()
        self.serial_log = open(f"{out}/serial.log", "w", buffering=1)

    def say(self, *a):
        print(f"[{time.time() - self.t0:5.0f}s]", *a, flush=True)

    def check(self, what, ok, more=""):
        self.results.append((bool(ok), what, more))
        self.say("ok  " if ok else "BAD ", what, more)
        return ok

    # -- the image ---------------------------------------------------------------
    def fetch(self):
        img = self.s["image"]
        if isinstance(img, tuple):
            page = sh("curl", "-fsSL", img[0])
            img = img[0] + sorted(set(re.findall(img[1], page)))[-1]
        self.say("image", img)
        self.iso = f"/tmp/{self.name}.iso"
        if not os.path.exists(self.iso):
            subprocess.run(["curl", "-fsSL", "--retry", "3", "-o", self.iso, img], check=True)
        self.image = os.path.basename(img)

    def card(self):
        """Raspberry Pi OS: room on the card, a user as the Raspberry Pi Imager makes one, a kernel for QEMU."""
        img, m = "/tmp/card.img", "/tmp/card"
        os.makedirs(m, exist_ok=True)
        script = f"""
set -eux
xz -dc {self.iso} | cp --sparse=always /dev/stdin {img}
truncate -s 16G {img}
growpart {img} 2 || sfdisk -N 2 --no-reread {img} <<<', +'
L=$(losetup -fP --show {img})
e2fsck -fy ${{L}}p2 >/dev/null || true
resize2fs ${{L}}p2
mount ${{L}}p2 {m}; mount ${{L}}p1 {m}/boot/firmware
cat {m}/boot/firmware/cmdline.txt
echo "{self.s['user']}:$(openssl passwd -6 {self.s['password']})" >{m}/boot/firmware/userconf.txt
for d in dev proc sys; do mount --bind /$d {m}/$d; done
mv {m}/etc/resolv.conf {m}/etc/resolv.conf.was || true
cat /etc/resolv.conf >{m}/etc/resolv.conf
# Its first disk holds only what a real Pi needs; the disk here is another one.
echo MODULES=most >{m}/etc/initramfs-tools/conf.d/zz-virtual-machine
printf '%s\\n' virtio_pci virtio_blk >>{m}/etc/initramfs-tools/modules
chroot {m} sh -c 'apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -qy linux-image-arm64 && apt-get clean' >/tmp/card.log 2>&1 || (tail -n 40 /tmp/card.log; exit 1)
rm {m}/etc/resolv.conf; mv {m}/etc/resolv.conf.was {m}/etc/resolv.conf || true
# The desktop draws without a graphics card.
echo WLR_RENDERER=pixman >>{m}/etc/environment
K=$(ls {m}/boot | grep '^vmlinuz-.*arm64$' | tail -n 1)
install -m 644 {m}/boot/$K /tmp/vmlinuz
install -m 644 {m}/boot/initrd.img-${{K#vmlinuz-}} /tmp/initrd
lsinitramfs /tmp/initrd | grep virtio_blk
for d in dev proc sys boot/firmware; do umount {m}/$d; done
umount {m}
echo "ROOT=$(blkid -s PARTUUID -o value ${{L}}p2)"
losetup -d $L
chmod 666 {img}
"""
        p = subprocess.run(["sudo", "bash", "-c", script], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        print(p.stdout[-6000:], flush=True)
        root = re.search(r"^ROOT=(\S+)", p.stdout, re.M)[1]
        self.append = f"root=PARTUUID={root} rootfstype=ext4 rootwait rw console=tty0 console=ttyAMA0,115200"
        self.disk = img

    def deck(self):
        """The Steam Deck's repair image with room in its home folder, and its own kernel with a serial console."""
        img, m = "/tmp/deck.img", "/tmp/deck"
        os.makedirs(m, exist_ok=True)
        script = f"""
set -eu
bunzip2 -c {self.iso} | cp --sparse=always /dev/stdin {img}
rm {self.iso}
truncate -s +20G {img}
growpart {img} 5
L=$(losetup -fP --show {img})
e2fsck -fy ${{L}}p5 >/dev/null || true
resize2fs ${{L}}p5
mount -o ro ${{L}}p3 {m}
install -m 644 {m}/boot/vmlinuz-linux-neptune* /tmp/vmlinuz
install -m 644 $(ls {m}/boot/initramfs-linux-neptune*.img | grep -v fallback) /tmp/initrd
umount {m}
mount -o ro ${{L}}p2 {m}
grep vmlinuz {m}/EFI/steamos/grub.cfg || cat {m}/EFI/steamos/grub.cfg
umount {m}
losetup -d $L
chmod 666 {img}
"""
        p = subprocess.run(["sudo", "bash", "-c", script], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        print(p.stdout[-4000:], flush=True)
        args = re.search(r"vmlinuz\S*\s+(.*)$", p.stdout, re.M)[1]
        keep = [w for w in args.split() if "$" not in w and w not in ("quiet", "splash")]
        self.append = " ".join(keep + ["console=tty0", "console=ttyS0,115200"])
        self.disk = img

    def kernel(self):
        """The kernel, its first disk and its options, as the image's own boot menu has them."""
        m = "/tmp/iso"
        os.makedirs(m, exist_ok=True)
        sh("sudo", "mount", "-o", "loop,ro", self.iso, m)
        cfgs = sh("sudo", "find", m, "-name", "*.cfg", "-path", "*[gG][rR][uU][bB]*").split("\n")
        cfgs = sorted((c for c in cfgs if c), key=len)
        linux = None
        for c in cfgs:
            text = sh("sudo", "cat", c)
            a = re.search(r"^\s*linux(?:efi)?\s+(\S+)\s*(.*)$", text, re.M)
            b = re.search(r"^\s*initrd(?:efi)?\s+(\S+)", text, re.M)
            if a and b:
                linux, args, initrd = a[1], a[2], b[1]
                break
        if not linux:
            raise SystemExit(f"no boot entry in {cfgs}")
        for src, dst in ((linux, "vmlinuz"), (initrd, "initrd")):
            src = re.sub(r"^\([^)]*\)|\$\w+", "", src)
            sh("sudo", "install", "-m", "644", m + "/" + src.lstrip("/"), f"/tmp/{dst}")
        self.say("boot entry:", linux, args)
        drop = {"quiet", "splash", "rhgb", "--", "---"}
        keep = [w for w in args.split() if w not in drop and "$" not in w]
        self.append = " ".join(keep + ["console=tty0", "console=ttyS0,115200"])
        sh("sudo", "umount", m)

    # -- the machine ----------------------------------------------------------------
    def start(self):
        for f in ("/tmp/qmp", "/tmp/ser"):
            if os.path.exists(f):
                os.remove(f)
        if self.name == "pi-os":
            # A Pi 4 with 4 GB, as far as QEMU goes.
            computer = ["qemu-system-aarch64", "-machine", "virt", "-accel", "tcg,thread=multi", "-cpu", "cortex-a72",
                        "-m", "4G", "-drive", f"file={self.disk},if=virtio,format=raw,cache=unsafe",
                        "-device", "virtio-gpu-pci,xres=1280,yres=720"]
        else:
            computer = ["qemu-system-x86_64", "-machine", "q35,accel=kvm", "-cpu", "host", "-m", "11G",
                        "-device", "virtio-vga,xres=1280,yres=800"]
            if self.name == "steamos":
                computer += ["-drive", f"file={self.disk},if=virtio,format=raw,cache=unsafe"]
            else:
                computer += ["-cdrom", self.iso]
            sh("truncate", "-s", "30G", "/tmp/room.img")
            computer += ["-drive", "file=/tmp/room.img,if=virtio,format=raw,cache=unsafe"]
        self.power(computer + [
            "-smp", "4", "-kernel", "/tmp/vmlinuz", "-initrd", "/tmp/initrd", "-append", self.append, "-display", "none",
            "-device", "qemu-xhci", "-device", "usb-tablet", "-device", "usb-kbd",
            "-audiodev", "none,id=a", "-device", "intel-hda", "-device", "hda-duplex,audiodev=a",
            "-netdev", "user,id=n", "-device", "virtio-net-pci,netdev=n,romfile=",
            "-qmp", "unix:/tmp/qmp,server,nowait", "-serial", "unix:/tmp/ser,server,nowait"])

    def power(self, command):
        self.qemu = subprocess.Popen(command)
        time.sleep(2)
        self.q = socket.socket(socket.AF_UNIX)
        self.q.connect("/tmp/qmp")
        self.qf = self.q.makefile("rw")
        self.qf.readline()
        self.qmp("qmp_capabilities")
        self.ser = socket.socket(socket.AF_UNIX)
        self.ser.connect("/tmp/ser")
        threading.Thread(target=self.read_serial, daemon=True).start()

    def read_serial(self):
        while True:
            d = self.ser.recv(65536)
            if not d:
                return
            d = re.sub(r"\x1b(\[[0-9;?]*[a-zA-Z]|\][^\x07\x1b]*(\x07|\x1b\\))|\r", "", d.decode("utf-8", "replace"))
            self.serial_log.write(d)
            self.buf += d

    def qmp(self, cmd, **args):
        self.qf.write(json.dumps({"execute": cmd, "arguments": args}) + "\n")
        self.qf.flush()
        while True:
            r = json.loads(self.qf.readline())
            if "return" in r or "error" in r:
                return r

    def send(self, text):
        self.ser.sendall(text.encode())

    def pause(self, seconds):
        time.sleep(seconds * self.slow)

    def wait(self, pattern, seconds):
        end = time.time() + seconds * self.slow
        while time.time() < end:
            m = re.search(pattern, self.buf)
            if m:
                self.buf = self.buf[m.end():]
                return m
            if self.qemu.poll() is not None:
                raise SystemExit("QEMU stopped")
            time.sleep(0.3)
        return None

    def login(self):
        for _ in range(40):
            if "Dropping to a shell!" in open(f"{self.out}/serial.log", errors="replace").read():
                raise SystemExit("it doesn't find its disk")
            self.send("\n")
            m = self.wait(r"(login: ?$)|([$#] ?$)", 10)
            if m and m[1]:
                self.send(self.s["user"] + "\n")
                if self.wait(r"[Pp]assword: ?$", 4):
                    self.send(self.s.get("password", "") + "\n")
                time.sleep(3)
            elif m:
                break
        else:
            self.shot("no-login")
            raise SystemExit("no login on the serial console")
        self.send("exec bash --norc\n")
        time.sleep(1)
        self.send("stty -echo; PS1=; PS2=; unset PROMPT_COMMAND; bind 'set enable-bracketed-paste off'\n")
        time.sleep(1)
        rc, o = self.run("id -un; . /etc/os-release; echo \"$PRETTY_NAME\"; uname -r; getconf GNU_LIBC_VERSION")
        self.say("in as", o.replace("\n", ", "))

    def run(self, cmd, seconds=60):
        """A command as the desktop's user: (exit code, what it said)."""
        self.buf = ""
        self.send(f"{{ {cmd}\n}} </dev/null >/tmp/o 2>&1; r=$?; echo; echo @@A; tail -c 6000 /tmp/o; echo \"@@B$r@@\"\n")
        m = self.wait(r"(?s)@@A\n(.*?)\n?@@B(\d+)@@", seconds)
        if not m:
            self.say("no answer from:", cmd)
            self.send("\x03\n")
            time.sleep(2)
            return 124, ""
        return int(m[2]), m[1].strip()

    def desk(self, cmd, unit=""):
        """Starts a program on the desktop, as if from its menu."""
        u = f"--unit={unit} " if unit else ""
        return self.run(f"systemd-run --user --collect -p KillMode=process {u}{cmd}")

    # -- eyes and hands -------------------------------------------------------------
    def shot(self, name):
        self.n += 1
        ppm = "/tmp/shot.ppm"
        self.qmp("screendump", filename=ppm)
        time.sleep(0.3)
        f = f"{self.out}/{self.n:02d}-{name}.png"
        sh("convert", ppm, f)
        return f

    def words(self):
        """The words on the screen, (text, x, y, half its width): once for each way of looking at it."""
        ppm = "/tmp/ocr.ppm"
        self.qmp("screendump", filename=ppm)
        time.sleep(0.3)
        images = []
        for extra in (["-colorspace", "Gray"], ["-colorspace", "Gray", "-negate"]):
            found = []
            sh("convert", ppm, *extra, "-resize", "250%", "-sharpen", "0x1", "/tmp/ocr.png")
            tsv = subprocess.run(["tesseract", "/tmp/ocr.png", "-", "--psm", "11", "tsv"], capture_output=True, text=True).stdout
            for r in csv.DictReader(io.StringIO(tsv), delimiter="\t", quoting=csv.QUOTE_NONE):
                if (r["text"] or "").strip() and float(r["conf"]) > 30:
                    x = (int(r["left"]) + int(r["width"]) / 2) / 2.5
                    y = (int(r["top"]) + int(r["height"]) / 2) / 2.5
                    found.append((r["text"].strip(), x, y, int(r["width"]) / 5))
            images.append(found)
        w, h = sh("identify", "-format", "%w %h", ppm).split()
        self.size = int(w), int(h)
        return images

    def buttons(self):
        """Coloured buttons, each read by itself: tesseract overlooks them in the whole picture."""
        ppm = "/tmp/ocr.ppm"
        a = np.asarray(Image.open(ppm).convert("RGB")).astype(int)
        code = (a[..., 0] << 16) | (a[..., 1] << 8) | a[..., 2]
        colours, n = np.unique(code[np.ptp(a, axis=2) > 50], return_counts=True)
        out = []
        for c in colours[n > 500][np.argsort(-n[n > 500])][:25]:
            areas, _ = ndimage.label(code == c)
            for box in ndimage.find_objects(areas):
                h, w = (d.stop - d.start for d in box)
                if not (20 <= h <= 50 and 40 <= w <= 260) or (code[box] == c).mean() < 0.4:
                    continue
                inside = a[box][4:-4, 6:-6]
                far = np.abs(inside - [c >> 16, c >> 8 & 255, c & 255]).sum(axis=2)
                text = Image.fromarray((255 - np.clip(far, 0, 255)).astype("uint8"))
                text = ImageOps.expand(text.resize((text.width * 4, text.height * 4), Image.LANCZOS), 30, 255)
                text.save("/tmp/button.png")
                read = subprocess.run(["tesseract", "/tmp/button.png", "-", "--psm", "7"], capture_output=True, text=True).stdout
                out.append((read.strip(), box[1].start + w / 2, box[0].start + h / 2))
        return out

    def phrases(self):
        """words() joined to what stands together on a line, so that "Install" isn't found in "Install Linux Mint"."""
        out = []
        for image in self.words():
            lines = []
            for text, x, y, half in sorted(image, key=lambda w: w[1]):
                for line in lines:
                    if abs(line[2] - y) < 7 and 0 < x - half - line[3] < 16:
                        line[0] += " " + text
                        line[3] = x + half
                        break
                else:
                    lines.append([text, x - half, y, x + half])
            out += [(t, (a + b) / 2, y) for t, a, y, b in lines]
        return out + self.buttons()

    def see(self, pattern, seconds=30, last=True):
        end = time.time() + seconds * self.slow
        while True:
            hits = [w for w in self.phrases() if re.fullmatch(pattern, w[0])]
            if hits:
                return hits[-1 if last else 0]
            if time.time() > end:
                return None
            time.sleep(2)

    def click(self, pattern, seconds=30, last=True, double=False):
        hit = self.see(pattern, seconds, last)
        if not hit:
            self.say("not on the screen:", pattern, "|", " / ".join(w[0] for w in self.phrases())[:900])
            self.shot("missing-" + re.sub(r"\W+", "", pattern)[:20])
            return False
        self.say("click", hit)
        self.click_at(hit[1], hit[2], double)
        return True

    def click_at(self, x, y, double=False):
        w, h = self.size
        self.qmp("input-send-event", events=[
            {"type": "abs", "data": {"axis": "x", "value": int(x / w * 32767)}},
            {"type": "abs", "data": {"axis": "y", "value": int(y / h * 32767)}}])
        time.sleep(0.4)
        for _ in range(2 if double else 1):
            for down in (True, False):
                self.qmp("input-send-event", events=[{"type": "btn", "data": {"down": down, "button": "left"}}])
                time.sleep(0.08)
        time.sleep(1)

    def key(self, *keys):
        self.qmp("send-key", keys=[{"type": "qcode", "data": k} for k in keys])
        time.sleep(0.25)

    def type(self, text):
        names = {" ": "spc", "-": "minus", ".": "dot", "/": "slash"}
        for c in text:
            if c.isupper():
                self.key("shift", c.lower())
            else:
                self.key(names.get(c, c))

    # -- StepStream -------------------------------------------------------------------
    def config(self):
        return f"~/.var/app/{APP}/config/stepcraft" if self.how == "flatpak" else "~/.config/stepcraft"

    def log(self):
        return self.run(f"cat {self.config()}/logs/stepcraft.log")[1]

    def stop_game(self):
        self.run(f"flatpak kill {APP} 2>/dev/null; pkill -x stepcraft; sleep 2; pkill -9 -x stepcraft; true")

    def room(self):
        """A live system keeps everything in memory, too little for a Flatpak's runtime. A disk for those."""
        rc, o = self.run("""d=$(lsblk -dno NAME,SIZE | awk '$2=="30G"{print $1}'); echo "disk $d"
sudo mkfs.ext4 -q /dev/$d && sudo mkdir -p /run/room && sudo mount /dev/$d /run/room && sudo mkdir -p /run/room/tmp /run/room/user &&
sudo chmod 1777 /run/room/tmp && sudo chown $(id -u):$(id -g) /run/room/user && sudo cp -a /var/lib/flatpak /run/room/system &&
mkdir -p ~/.local/share/flatpak ~/.var && sudo mount --bind /run/room/system /var/lib/flatpak && sudo mount --bind /run/room/user ~/.local/share/flatpak &&
sudo mount --bind /run/room/tmp /var/tmp; command -v restorecon && sudo restorecon -R /run/room /var/lib/flatpak; df -h /var/lib/flatpak ~/.local/share/flatpak; flatpak remotes --show-details""", 120)
        self.say("room:", o)

    def open_package(self):
        """The download opened from the file manager, and every button on the way pressed."""
        f = f"StepStream-linux-{self.arch}.{self.s['kind']}"
        release = RELEASE
        if self.local:
            threading.Thread(target=serve, args=(self.local,), daemon=True).start()
            release = "http://10.0.2.2:8000/"
        rc, o = self.run(f"mkdir -p ~/Downloads && cd ~/Downloads && (curl -fsSLO {release}{f} || wget -q {release}{f}) && ls -l {f} && xdg-mime query filetype {f}", 400)
        self.check("the package downloads", rc == 0, o.split("\n")[-1])
        rc, o = self.run(f"xdg-mime query default $(xdg-mime query filetype ~/Downloads/{f})")
        self.say("opens with", o or "no answer")
        self.desk(f"xdg-open $HOME/Downloads/{f}", "open-package")
        self.pause(25)
        self.shot("package-open")
        test = "dpkg -s stepstream | grep -q 'ok installed'" if self.s["kind"] == "deb" else f"flatpak info {APP} >/dev/null"
        ok = False
        # Ignore: Fedora asks whether to add other programs' sources. People may say no.
        buttons = r"(.{0,3}Install from .+|Install|Install Package|Install Anyway|Continue|Authenticate|Ignore|OK|Yes)"
        for i in range(8):
            hit = self.see(buttons, 40, last=False)
            if not hit:
                self.click(buttons, 1)  # says what there is instead
                break
            if self.see(r"(Password.*|.*[Aa]uthentication.*)", 0):
                self.type(self.s.get("password", ""))
                self.key("ret")
                self.say("password given")
            else:
                self.say("click", hit)
                self.click_at(hit[1], hit[2])
            self.pause(6)
            self.shot(f"after-click-{i + 1}")
            for _ in range(20):
                if self.run(test)[0] == 0:
                    ok = True
                    break
                if self.see(buttons, 0):
                    break
                self.pause(10)
            if ok:
                break
        self.pause(5)
        self.shot("package-done")
        return self.check("installing by clicking", ok)

    def install_by_terminal(self):
        f = f"$HOME/Downloads/StepStream-linux-{self.arch}.{self.s['kind']}"
        if self.s["kind"] == "deb":
            rc, o = self.run(f"sudo apt-get update -q >/dev/null; sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y {f}", 600)
        else:
            rc, o = self.run(f"flatpak install --user -y --noninteractive {f}", 900)
        self.check("installing in a terminal", rc == 0, "" if rc == 0 else o[-1500:])

    def from_menu(self, name):
        """The menu, the name typed, Enter: as people start a program."""
        self.key("esc")
        self.key("meta_l")
        self.pause(4)
        self.type("stepstream")
        self.pause(4)
        self.shot(f"{name}-menu")
        self.key("ret")
        self.pause(30)
        self.shot(f"{name}-started")
        log = self.log()
        self.check("starts from the menu", "first frame" in log)
        for line in log.split("\n"):
            if re.search(r"GPU:|visualizer: (?:projectM|OpenGL)|songs \(|audio|first frame|WARN|ERROR|panic", line):
                self.say("   log:", line[:220])
        self.check("has sound", "no audio device" not in log)
        self.save_log(name)
        return log

    def save_log(self, name):
        open(f"{self.out}/{name}-stepcraft.log", "w").write(self.log())

    def play(self, name):
        run = f"flatpak run {APP}" if self.how == "flatpak" else "/usr/bin/stepstream" if self.how == "deb" else "$HOME/.local/share/StepStream/stepcraft"
        self.desk(f"{run} --autoplay --profile C450 --show-all --quit-after 75", f"play-{name}")
        self.pause(35)
        self.shot(f"{name}-song")
        self.pause(15)
        self.shot(f"{name}-song")
        log = self.log()
        self.check("finds its own songs", re.search(r" [1-9]\d* songs \(", log), "".join(re.findall(r"\d+ songs \(", log)[-1:]).strip(" ("))
        self.check("the MilkDrop visualizer runs", "visualizer: projectM " in log and "projectM stopped" not in log, "".join(re.findall(r"visualizer: (?:projectM|OpenGL).*", log)[-1:])[:160])
        self.save_log(name + "-song")
        self.pause(35)
        self.check("closes by itself when told to", self.run("pgrep -x stepcraft")[0] != 0)
        self.stop_game()

    def one_command(self):
        rc, o = self.run("command -v wget curl")
        self.say("has", o.replace("\n", " "))
        get = "wget -qO-" if "wget" in o else "curl -fsSL"
        rc, o = self.run(f"{get} https://stepstreamgame.com/install.sh | bash -s -- --kiosk 1", 900)
        self.say(o[-1500:])
        self.check("the one command", rc == 0 and "StepStream is installed" in o)
        self.check("it sets up the kiosk", self.run("grep -- '--kiosk --pads=1' ~/.config/autostart/stepstream-kiosk.desktop")[0] == 0)
        self.run("rm -f ~/.config/autostart/stepstream-kiosk.desktop")
        self.how = "deb" if self.run("dpkg -s stepstream | grep -q 'ok installed'")[0] == 0 else "zip"

    def go(self):
        self.how = self.s["kind"]
        self.fetch()
        if self.name == "pi-os":
            self.card()
        elif self.name == "steamos":
            self.deck()
        else:
            self.kernel()
        self.start()
        self.login()
        self.pause(60)
        self.shot("desktop")
        self.run("gsettings set org.gnome.desktop.session idle-delay 0; gsettings set org.cinnamon.desktop.session idle-delay 0; loginctl; systemctl --user show-environment | grep -E 'DISPLAY|XDG_CURRENT'")
        if self.s["kind"] == "flatpak" and self.name != "steamos":
            self.room()
        # The system's own welcome.
        self.click(r"(Not Now|Skip|Close|Later)", 5)
        self.key("esc")
        self.shot("ready")
        if not self.open_package():
            self.install_by_terminal()
        self.run("pkill -f 'gnome-software|plasma-discover|captain|gdebi|qapt|mintinstall'; true")
        self.from_menu("package")
        self.stop_game()
        self.play("package")
        if self.s["kind"] == "deb":
            rc, o = self.run("sudo apt-get remove -y stepstream && test ! -e /opt/stepstream", 120)
        else:
            rc, o = self.run(f"flatpak uninstall -y --noninteractive {APP} || sudo flatpak uninstall -y --noninteractive {APP}", 120)
        self.check("removing it", rc == 0, "" if rc == 0 else o[-500:])
        self.one_command()
        self.from_menu("command")
        self.stop_game()
        self.play("command")

    def finish(self):
        with open(f"{self.out}/report.txt", "w") as f:
            f.write(f"{self.name}: {getattr(self, 'image', '?')}\n")
            for ok, what, more in self.results:
                f.write(f"{'ok ' if ok else 'BAD'} {what}{': ' + more if more else ''}\n")
        print(open(f"{self.out}/report.txt").read())
        if hasattr(self, "qemu"):
            self.qemu.kill()

    def main(self):
        try:
            self.go()
        except BaseException as e:
            self.check("the test itself", False, repr(e))
            if hasattr(self, "qf"):
                self.shot("end")
            raise
        finally:
            self.finish()
        sys.exit(0 if all(r[0] for r in self.results) else 1)


if __name__ == "__main__":
    VM(*sys.argv[1:4]).main()
