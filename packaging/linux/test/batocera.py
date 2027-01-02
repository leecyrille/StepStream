#!/usr/bin/env python3
"""Tries StepStream's kiosks on Batocera, in a virtual machine: packaging/linux/test/batocera.py batocera out/

Starts Batocera's own image from an empty disk, runs the one command over SSH as docs/BATOCERA.md says, starts each
kiosk from Batocera's menu, tries the keys that quit the everyday launchers, makes one start with the machine as
"Launch at start" does, and switches the machine off and on. Needs what vm.py needs, and sshpass.
"""
import os
import shlex
import subprocess
import sys
import time

from vm import SYSTEMS, VM

SYSTEMS["batocera"] = dict(image=("https://mirrors.o2switch.fr/batocera/x86_64/stable/last/", r"batocera-x86_64-[\w.-]+?\.img\.gz"),
                           user="root", password="linux", kind="batocera")
PORTS = "/userdata/roms/ports"


class Batocera(VM):
    def start(self):
        self.disk = "/tmp/batocera.img"
        subprocess.run(["bash", "-c", f"set -e; gzip -dc {self.iso} | cp --sparse=always /dev/stdin {self.disk}; rm {self.iso}; truncate -s 24G {self.disk}"], check=True)
        # A PC's own way of starting: Batocera's boot menu, a SATA disk.
        self.power([
            "qemu-system-x86_64", "-machine", "q35,accel=kvm", "-cpu", "host", "-smp", "4", "-m", "8G", "-display", "none",
            "-drive", f"file={self.disk},if=ide,format=raw,cache=unsafe", "-device", os.environ.get("GPU", "VGA"),
            "-device", "qemu-xhci", "-device", "usb-tablet", "-device", "usb-kbd",
            "-audiodev", "none,id=a", "-device", "intel-hda", "-device", "hda-duplex,audiodev=a",
            "-netdev", "user,id=n,hostfwd=tcp:127.0.0.1:2232-:22", "-device", "e1000,netdev=n",
            "-qmp", "unix:/tmp/qmp,server,nowait", "-serial", "unix:/tmp/ser,server,nowait"])

    def run(self, cmd, seconds=60):
        ssh = ["sshpass", "-p", "linux", "ssh", "-p", "2232", "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null",
               "-o", "LogLevel=ERROR", "-o", "ConnectTimeout=5", "root@127.0.0.1", "bash -lc " + shlex.quote(cmd)]
        try:
            p = subprocess.run(ssh, text=True, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=seconds)
            return p.returncode, p.stdout.strip()
        except subprocess.TimeoutExpired:
            return 124, ""

    def until(self, cmd, seconds):
        end = time.time() + seconds
        while time.time() < end:
            if self.run(cmd, 15)[0] == 0:
                return True
            time.sleep(3)
        return False

    def menu(self):
        """Batocera is up and its menu answers."""
        return self.until("curl -fs http://127.0.0.1:1234/systems >/dev/null", 300)

    def config(self):
        return "/userdata/system/configs/stepcraft"

    def hold(self, *keys, seconds=4):
        for down in (True, False):
            self.qmp("input-send-event", events=[
                {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": k}}} for k in keys])
            time.sleep(seconds if down else 0.5)

    def launch(self, name):
        self.run(f"rm -f {self.config()}/logs/stepcraft.log; curl -fs -X POST --data-binary {shlex.quote(f'{PORTS}/{name}.sh')} http://127.0.0.1:1234/launch")
        ok = self.until("grep -q 'first frame' /userdata/system/configs/stepcraft/logs/stepcraft.log", 90)
        time.sleep(8)
        self.shot(name.replace(" ", "-").strip("()"))
        return ok

    def go(self):
        self.fetch()
        self.start()
        for _ in range(4):
            time.sleep(20)
            self.shot("starting")
        up = self.menu()
        self.shot("menu")
        if not self.check("Batocera starts", up, self.run("batocera-version")[1]):
            raise SystemExit("no answer from Batocera")
        rc, o = self.run("curl -fsSL https://stepstreamgame.com/install.sh | bash", 900)
        self.say(o[-1800:])
        self.check("the one command", rc == 0 and "StepStream is installed" in o)
        self.run("curl -fs http://127.0.0.1:1234/reloadgames")
        time.sleep(20)
        self.menu()
        running = "pgrep -x stepcraft"
        for pads in ("1 Pad", "2 Pad", "All Pads"):
            name = f"StepStream (Kiosk {pads})"
            self.check(f"{name} starts from the menu", self.launch(name), self.run("tr '\\0' ' ' </proc/$(pgrep -x stepcraft)/cmdline")[1])
            if pads == "1 Pad":
                command = self.run("ps -eo args | grep '[e]mulatorlauncher' | head -n 1")[1]
                self.say("Batocera's own command:", command)
                self.say(self.run("cat /userdata/system/configs/stepcraft/logs/stepcraft.log")[1][-3000:])
            self.hold("esc", "ret")
            self.hold("esc")
            self.check("Esc and Enter don't close it", self.run(running)[0] == 0)
            self.hold("alt", "f4", seconds=0.3)
            self.check("Alt + F4 closes it", self.until(f"! {running}", 20))
            self.check("Batocera's menu is back", self.menu())
            time.sleep(5)
        # What the menu's "Launch at start" saves.
        rom = f"{PORTS}/StepStream (Kiosk 1 Pad).sh"
        self.run(f"batocera-settings-set global.bootgame.path {shlex.quote(rom)}; batocera-settings-set global.bootgame.cmd {shlex.quote(command)}")
        self.say(self.run("grep bootgame /userdata/system/batocera.conf")[1])
        self.run(f"rm -f {self.config()}/logs/stepcraft.log; sync; (sleep 1; reboot) >/dev/null 2>&1 &")
        time.sleep(30)
        ok = self.until("grep -q 'first frame' /userdata/system/configs/stepcraft/logs/stepcraft.log", 300)
        time.sleep(8)
        self.shot("after-restart")
        args = self.run("tr '\\0' ' ' </proc/$(pgrep -x stepcraft)/cmdline")[1]
        self.check("the kiosk starts with the machine", ok and "--kiosk --pads=1" in args, args)
        self.hold("esc", "ret")
        self.check("Esc and Enter don't close it", self.run(running)[0] == 0)
        self.save_log("kiosk")


if __name__ == "__main__":
    Batocera(*sys.argv[1:4]).main()
