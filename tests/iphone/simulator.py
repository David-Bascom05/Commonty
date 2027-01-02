#!/usr/bin/env python3
"""The iPhone app in Apple's simulator, on a Mac with Xcode: installed, opened,
then walked through its screens with made-up data (app/tauri/src/walk.rs), a
picture of each step kept.
  python3 tests/iphone/simulator.py <Commonty.app> <folder for the pictures> <commonty-users-local> <commonty-storage-box>
Between the two a person signs up at a users service made up for the run, with
a box of its own, both on this Mac (app/tauri/src/signintest.rs), Face ID answered from here.
A simulator of its own is made for the run and deleted after it. What only a
real iPhone can show is not tested here: the Secure Enclave, when iOS starts the
backup of a locked phone, battery use."""
import hashlib
import json
import os
import re
import secrets
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import zlib
from pathlib import Path

APP_ID = "org.commonty.app"
PHONE = "iPhone 17"
# the first start of a new simulator is slow; the walk ends by itself before this
OPENS, SIGNS_IN, WALKS = 300, 600, 2400
USERS = "127.0.0.1:8788"
BOX = "127.0.0.1:8789"


def simctl(*args, **how):
    return subprocess.run(["xcrun", "simctl", *map(str, args)], check=True, text=True, timeout=300, **how)


def newest(listed):
    """The newest iOS this Mac has a simulator of, and a phone it can be"""
    runtimes = [r for r in listed["runtimes"] if r["isAvailable"] and r["platform"] == "iOS"]
    if not runtimes:
        raise SystemExit("this Mac has no simulator for iOS")
    runtime = max(runtimes, key=lambda r: [int(n) for n in r["version"].split(".")])
    phones = [d for d in runtime["supportedDeviceTypes"] if d["productFamily"] == "iPhone"]
    phone = next((d for d in phones if d["name"] == PHONE), phones[-1])
    return runtime, phone


class Phone:
    def __init__(self, pictures):
        self.began, self.looked = time.time(), False
        runtime, phone = newest(json.loads(simctl("list", "runtimes", "--json", capture_output=True).stdout))
        self.pictures = Path(pictures)
        self.pictures.mkdir(parents=True, exist_ok=True)
        self.id = simctl("create", "commonty-test", phone["identifier"], runtime["identifier"], capture_output=True).stdout.strip()
        print(f"simulator: {phone['name']}, iOS {runtime['version']}", flush=True)
        simctl("bootstatus", self.id, "-b", stdout=subprocess.DEVNULL)
        self.calm()

    def calm(self, most=420):
        """A simulator just made goes on setting itself up, and a screen's
        steps then wait minutes: the app opens once pictures come quickly"""
        began, quick = time.monotonic(), 0
        while quick < 5 and time.monotonic() - began < most:
            at = time.monotonic()
            self.picture("calm")
            quick = quick + 1 if time.monotonic() - at < 1.5 else 0
            time.sleep(2)
        (self.pictures / "calm.png").unlink(missing_ok=True)
        print(f"the simulator {'is calm' if quick == 5 else 'is still busy'} after {time.monotonic() - began:.0f} s", flush=True)

    def gone(self):
        subprocess.run(["xcrun", "simctl", "shutdown", self.id], check=False, timeout=120)
        subprocess.run(["xcrun", "simctl", "delete", self.id], check=False, timeout=120)

    def picture(self, name):
        simctl("io", self.id, "screenshot", "--type=png", self.pictures / f"{name}.png", stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def allow(self, service, version):
        """As if the person had allowed it: a question of iOS's own cannot be
        pressed from here. `version`: the one iOS writes for this service"""
        db = Path.home() / f"Library/Developer/CoreSimulator/Devices/{self.id}/data/Library/TCC/TCC.db"
        with sqlite3.connect(db, timeout=30) as c:
            c.execute("REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version, flags) "
                      "VALUES (?, ?, 0, 2, 2, ?, 0)", (service, APP_ID, version))
            print("allowed:", c.execute("SELECT service, auth_value, auth_version FROM access WHERE client = ?", (APP_ID,)).fetchall(), flush=True)

    def look_at_page(self):
        """Once: what the page's own process is doing, into the pictures'
        folder. A simulator's processes are this Mac's own, so its tools see them"""
        if self.looked:
            return
        self.looked = True
        into = self.pictures / "page"
        into.mkdir(exist_ok=True)
        ps = subprocess.run(["ps", "-axo", "pid=,rss=,%cpu=,etime=,comm="], capture_output=True, text=True, timeout=30).stdout
        web = [l for l in ps.splitlines() if "com.apple.WebKit." in l or l.endswith("/commonty-app")]
        (into / "processes.txt").write_text("\n".join(web) + "\n")
        for l in web:
            pid, name = l.split()[0], Path(l.split(None, 4)[4]).name
            for tool in (["sample", pid, "3"], ["vmmap", "-summary", pid]):
                done = subprocess.run(tool, capture_output=True, text=True, errors="replace", timeout=120)
                (into / f"{name}-{pid}-{tool[0]}.txt").write_text(done.stdout + done.stderr)
        self.log("page/log.txt")

    def log(self, name):
        """The simulator's log of the last minutes, of the app, its page and who ends them"""
        done = subprocess.run(["xcrun", "simctl", "spawn", self.id, "log", "show", "--last", "3m", "--style", "compact", "--predicate",
                               'subsystem == "com.apple.WebKit" OR process CONTAINS "WebKit" OR process IN {"ReportCrash", "runningboardd", "SpringBoard", "commonty-app", "tccd"}'],
                              capture_output=True, text=True, errors="replace", timeout=180)
        (self.pictures / name).write_text(done.stdout[-8_000_000:] + done.stderr)

    def crashes(self):
        """The crash reports made since the simulator was: a page's process that ended leaves one"""
        for r in (Path.home() / "Library/Logs/DiagnosticReports").rglob("*.ips"):
            if r.stat().st_mtime > self.began:
                shutil.copy(r, self.pictures)
                print(f"a crash report: {r.name}", flush=True)

    def run(self, *args, most, each=lambda line: None, env=None):
        """The app started with these arguments until it ends: what it wrote.
        A picture it asks for (walk.rs, `shot`) is taken while it waits"""
        data = Path(simctl("get_app_container", self.id, APP_ID, "data", capture_output=True).stdout.strip())
        wanted = data / "tmp/walk-shot"
        said = []
        p = subprocess.Popen(["xcrun", "simctl", "launch", "--console", "--terminate-running-process", self.id, APP_ID, *args], text=True, errors="replace",
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=os.environ | {f"SIMCTL_CHILD_{k}": v for k, v in ({"COMMONTY_TEST_NO_WEBGL": "1"} | (env or {})).items()})

        def read():
            for line in p.stdout:
                said.append(line.rstrip("\n"))
                print(line, end="", flush=True)
                if "the page stopped answering" in line or "web process terminated" in line:
                    self.look_at_page()
                each(line)

        reader = threading.Thread(target=read, daemon=True)
        reader.start()
        end = time.monotonic() + most
        while p.poll() is None and time.monotonic() < end:
            if wanted.exists():
                self.picture(wanted.read_text())
                wanted.unlink()
            time.sleep(0.05)
        if p.poll() is None:
            self.picture("stopped")
            subprocess.run(["xcrun", "simctl", "terminate", self.id, APP_ID], check=False, timeout=60)
            p.kill()
            raise SystemExit(f"{' '.join(args)}: not ended after {most} s")
        reader.join(600)  # it may be looking at the page
        return said


class FaceID:
    """Face ID in the simulator: a face known to it, and the app allowed to
    ask, as a person allows it the first time; then the answer to a question"""
    def __init__(self, phone):
        self.phone = phone
        self.post("-s", "com.apple.BiometricKit.enrollmentChanged", "1")
        self.post("-p", "com.apple.BiometricKit.enrollmentChanged")
        phone.allow("kTCCServiceFaceID", 1)

    def post(self, *what):
        simctl("spawn", self.phone.id, "notifyutil", *what, stdout=subprocess.DEVNULL)

    def matches(self):
        self.post("-p", "com.apple.BiometricKit_Sim.pearl.match")


OWNER = "05" * 32
# the box's key is a test's, no one's, and by it the place the app knows the box at (config.rs, place_id)
SEED, PLACE = b"\x1e" * 32, 13726926977802907587


def fleet(admin, names, box):
    """The services of the made-up fleet: the users service and one box"""
    return json.dumps({"usersUrl": f"http://{USERS}", "usersOwner": OWNER, "adminKeys": [admin],
                       "usersNamesKey": names, "sshDomain": "commonty.org",
                       "testBoxes": [[PLACE, f"net:{box}?direct=http://{BOX}", "here", "home", "box"]]})


class Box:
    """The made-up fleet's box: the program a box runs, its disk a folder that goes with it"""
    def __init__(self, program, admin, names):
        self.dir = Path(tempfile.mkdtemp(prefix="commonty-box-"))
        (self.dir / "disk").mkdir()
        # a disk of its own: a box takes no upload onto one that is 90 % full, as a runner's may be
        self.disk = sys.platform == "darwin"
        if self.disk:
            image = self.dir / "disk.sparseimage"
            subprocess.run(["hdiutil", "create", "-quiet", "-size", "4g", "-type", "SPARSE", "-fs", "APFS", "-volname", "commonty-box", image], check=True, timeout=120)
            subprocess.run(["hdiutil", "attach", "-quiet", "-nobrowse", "-mountpoint", self.dir / "disk", image], check=True, timeout=120)
        config = self.dir / "box.json"
        (self.dir / "key").write_bytes(SEED)
        config.write_text(json.dumps({
            "listen": BOX, "data": str(self.dir / "disk/data"), "key_file": str(self.dir / "key"), "name": "box", "transport": False,
            "repair_every": 10**6, "users": f"http://{USERS}", "users_owner": OWNER, "users_names_key": names, "admin_keys": [admin]}))
        self.key = subprocess.run([program, "--config", config, "key"], check=True, capture_output=True, text=True, timeout=60).stdout.strip()
        self.log = self.dir / "log"
        with self.log.open("w") as log:
            self.server = subprocess.Popen([program, "--config", config, "serve"], stdout=log, stderr=subprocess.STDOUT)
        end = time.monotonic() + 60
        while "serving " not in self.log.read_text():
            if self.server.poll() is not None or time.monotonic() > end:
                raise SystemExit(f"the box did not start: {self.log.read_text()}")
            time.sleep(0.2)
        time.sleep(1.1)  # it takes nothing signed in the second it started

    def gone(self, keep):
        self.server.kill()
        self.server.wait(10)
        shutil.copy(self.log, keep / "box-log.txt")
        if self.disk:
            subprocess.run(["hdiutil", "detach", "-quiet", "-force", self.dir / "disk"], check=False, timeout=120)
        shutil.rmtree(self.dir, ignore_errors=True)


def picture(n, w=900, h=600):
    """A made-up picture, each its own, as a PNG"""
    def part(kind, data):
        return len(data).to_bytes(4, "big") + kind + data + zlib.crc32(kind + data).to_bytes(4, "big")
    rows = b"".join(b"\0" + bytes(v for x in range(w) for v in (x * n >> 2 & 255, y * n >> 1 & 255, n * 60 & 255)) for y in range(h))
    head = w.to_bytes(4, "big") + h.to_bytes(4, "big") + bytes([8, 2, 0, 0, 0])
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", head) + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b"")


def sign_in(phone, users, program):
    admin = subprocess.run([users, "admin-key"], check=True, capture_output=True, text=True, timeout=30).stdout.strip()
    service = subprocess.Popen([users, "invite", USERS, "-"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    box = None
    try:
        service.stdin.write(secrets.token_hex(32) + "\n")
        service.stdin.close()
        said = ""
        while "serving the users log" not in said or "Invite code: " not in said:
            line = service.stdout.readline()
            if not line:
                raise SystemExit(f"the users service did not start: {said}")
            said += line
        # its later lines read too, or a full pipe would stop it
        threading.Thread(target=service.stdout.read, daemon=True).start()
        names = re.search(r"names key ([0-9a-f]+),", said)[1]
        box = Box(program, admin, names)
        face = FaceID(phone)
        photos = [phone.pictures / f"made-{i}.png" for i in (1, 2, 3)]
        for i, p in enumerate(photos, 1):
            p.write_bytes(picture(i))
        simctl("addmedia", phone.id, *photos[:2])
        # (`simctl privacy grant photos` left the library closed on iOS 26.5)
        phone.allow("kTCCServicePhotos", 2)

        def each(line):
            if line.startswith("signin: asks for the person"):
                face.matches()
            elif line.startswith("signin: to be left"):
                threading.Thread(target=away, daemon=True).start()
            elif line.startswith("signin: another photo"):
                threading.Thread(target=simctl, args=("addmedia", phone.id, photos[2]), daemon=True).start()

        def away():
            simctl("launch", phone.id, "com.apple.Preferences", stdout=subprocess.DEVNULL)
            time.sleep(3)
            phone.picture("signin-9-left")
            time.sleep(25)
            simctl("launch", phone.id, APP_ID, stdout=subprocess.DEVNULL)

        out = phone.run("--signin-test", most=SIGNS_IN, each=each, env={
            "WALK_SHOT": "1",
            "COMMONTY_TEST_INVITE": re.search(r"^Invite code: (.+)$", said, re.M)[1].strip(),
            "COMMONTY_TEST_FLEET": fleet(admin, names, box.key),
        })
        if "signin: passed" not in out:
            phone.log("signin-log.txt")
            raise SystemExit("the sign-in did not pass")
    finally:
        if box:
            box.gone(phone.pictures)
        service.kill()
        service.wait(10)


def main(app, pictures, users, box):
    phone = Phone(pictures)
    try:
        simctl("install", phone.id, app)
        # what the system says of it too (a library it has not, an exception of
        # Apple's code) goes to what it writes
        if not any(l.startswith("smoke: the page loaded") for l in phone.run("--smoke", most=OPENS, env={"OS_ACTIVITY_DT_MODE": "YES"})):
            phone.picture("not-opened")
            phone.log("not-opened.txt")
            time.sleep(20)  # a crash report takes a moment
            raise SystemExit("the app did not open")
        # as a person opens it: the screen it begins with, from the real device
        simctl("launch", "--terminate-running-process", phone.id, APP_ID)
        time.sleep(8)
        phone.picture("opened")
        # the walk runs whatever became of the sign-in: each says its own faults
        wrong = []
        try:
            sign_in(phone, users, box)
        except SystemExit as e:
            wrong.append(str(e))
        said = phone.run("--walk", most=WALKS, env={"WALK_SHOT": "1"} | {k: v for k, v in os.environ.items() if k.startswith("WALK_")})
        until = os.environ.get("WALK_UNTIL")
        held = (lambda l: l == f"walk: stopped after {until} (WALK_UNTIL)") if until else (lambda l: l.endswith(" screens, no errors"))
        if not any(l.startswith("walk: ") and held(l) for l in said):
            wrong.append("the walk did not pass")
        if wrong:
            raise SystemExit("; ".join(wrong))
    finally:
        phone.crashes()
        phone.gone()


if __name__ == "__main__":
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    main(*sys.argv[1:])
