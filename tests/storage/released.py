#!/usr/bin/env python3
# The released storage programs beside this tree's, on one machine
# (docs/design/testing/storage-boxes.md). Three boxes on localhost keep their
# disks and keys while their program changes under them: one at a time from
# the release to this tree, as an update goes, then one back, as a failed
# boot rolls back. At every step the files read back, each box's repair moves
# and removes nothing, and new writes are taken. In two mixed states they also
# read with each box stopped in turn (2+1: the other two hold them whole). In
# the mixed fleet a new box's disk is lost, then a released box's, and repair
# puts each back. Once with the released client, once with this tree's.
#
#   released.py <released bin dir> <this tree's bin dir>
#
# Not covered: the storage Worker, the relay, the transport (boxes talk on
# Noise over TCP here) and a real TPM (a software key signs as one would).
import base64
import concurrent.futures
import json
import os
import pathlib
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time

BOXES = 3
DEADLINE = 60


class Failed(Exception):
    pass


def run(*args):
    done = subprocess.run([str(a) for a in args], capture_output=True, text=True, timeout=DEADLINE)
    if done.returncode != 0:
        # `init` prints a recovery key; its output is never shown
        said = "" if "init" in args else (done.stdout + done.stderr)[-2000:]
        raise Failed(f"{' '.join(str(a) for a in args)}: exit {done.returncode}\n{said}")
    return done.stdout


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def b64(raw):
    return base64.urlsafe_b64encode(raw).decode().rstrip("=")


def openssl(*args, data=None):
    return subprocess.run(["openssl", *args], input=data, capture_output=True, check=True).stdout


class Box:
    def __init__(self, root, number, owner, binaries):
        self.name = f"box{number}"
        self.dir = root / self.name
        self.dir.mkdir()
        self.config = self.dir / "box.json"
        self.server = None
        self.version = None
        self.settings = {
            "listen": f"127.0.0.1:{free_port()}",
            "data": str(self.dir / "data"),
            "key_file": str(self.dir / "key"),
            "name": self.name,
            "home": f"home{number}",
            "region": "here",
            "owners": [owner],
            "transport": False,
            # only the rounds this test asks for
            "repair_every": 10**6,
        }
        self.write()
        self.key = run(binaries / "commonty-storage-box", "--config", self.config, "key").strip()
        # a software key in the TPM's place, over the box's name and key
        tpm, at = self.dir / "tpm.pem", int(time.time())
        openssl("ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", str(tpm))
        self.tpm = b64(openssl("ec", "-in", str(tpm), "-pubout", "-outform", "DER"))
        message = f"commonty storage key v2\0{self.name}\0{self.key}\0{at}".encode()
        signed = openssl("dgst", "-sha256", "-sign", str(tpm), data=message)
        (self.dir / "key.tpm").write_text(f"{at} {b64(signed)}\n")

    def write(self):
        self.config.write_text(json.dumps(self.settings))

    def peer(self):
        return {"key": self.key, "name": self.name, "home": self.settings["home"], "region": "here",
                "addrs": [f"http://{self.settings['listen']}"]}

    def spec(self):
        return f"net:{self.key}?direct=http://{self.settings['listen']}&tpm={self.tpm}"

    def start(self, version, binaries):
        self.version = version
        self.program = binaries / "commonty-storage-box"
        log = (self.dir / "log").open("a")
        began = log.tell()
        self.server = subprocess.Popen([str(self.program), "--config", str(self.config), "serve"],
                                       stdout=log, stderr=subprocess.STDOUT)
        until(lambda: "serving " in (self.dir / "log").read_text()[began:], f"{self.name} ({version}) serving",
              self.server)
        # a box takes nothing signed in the second it started
        second = int(time.time())
        until(lambda: int(time.time()) > second, "the next second")

    def stop(self):
        if self.server:
            self.server.kill()
            self.server.wait()
            self.server = None

    def repair(self):
        said = run(self.program, "--config", self.config, "repair")
        # "4 stripe(s): rebuilt 0, removed 0, ..."; releases add counts
        found = re.search(r"(\d+) stripe\(s\): (.*)", said)
        counts = dict((name, int(n)) for name, n in re.findall(r"([a-z][a-z ]*?) (\d+)", found[2])) if found else {}
        if not {"rebuilt", "removed", "bad"} <= counts.keys():
            raise Failed(f"{self.name} ({self.version}): no repair report in {said!r}")
        return {"stripes": int(found[1]), **counts}


def until(holds, what, server=None):
    end = time.monotonic() + DEADLINE
    while not holds():
        if server is not None and server.poll() is not None:
            raise Failed(f"{what}: the server exited {server.returncode}")
        if time.monotonic() > end:
            raise Failed(f"{what}: not after {DEADLINE} s")
        time.sleep(0.02)


class Fleet:
    def __init__(self, root, versions, client):
        self.root, self.versions, self.client_version = root, versions, client
        self.device = root / "device"
        self.files = {}
        self.boxes = []
        self.added = False

    def client(self, *args):
        return run(self.versions[self.client_version] / "commonty-storage", "--dir", self.device, *args)

    def set_up(self):
        old = self.versions["released"]
        self.client("init")
        # the account file: a magic of 8 bytes, then the owner's root key
        owner = (self.device / "account").read_bytes()[8:40].hex()
        self.boxes = [Box(self.root, i, owner, old) for i in range(BOXES)]
        for box in self.boxes:
            box.settings["peers"] = [other.peer() for other in self.boxes if other is not box]
            box.write()
            box.start("released", old)
        self.wait_up()
        for box in self.boxes:
            self.client("boxes", "add", box.spec(), "--name", box.name, "--home", box.settings["home"],
                        "--region", "here")
        self.added = True

    def change(self, box, version):
        box.stop()
        box.start(version, self.versions[version])
        self.wait_up()

    def wait_up(self):
        if not self.added:
            return
        running = sum(box.server is not None for box in self.boxes)
        until(lambda: self.client("status").count(": up,") >= running, f"{running} boxes up")

    def write(self, path, size):
        data = os.urandom(size)
        source = self.root / "source"
        source.write_bytes(data)
        self.client("put", source, path)
        self.files[path] = data

    def read_all(self, step):
        for path, data in self.files.items():
            out = self.root / "out"
            out.unlink(missing_ok=True)
            # nothing from this device's own cache: the boxes' copies only
            shutil.rmtree(self.device / "cache", ignore_errors=True)
            (self.device / "cache").mkdir()
            self.client("get", path, out)
            if out.read_bytes() != data:
                raise Failed(f"{step}: {path} reads back changed")

    # `alone`: also read with each box stopped in turn. Each stop costs a
    # restart (a second), so it is asked where versions are mixed
    def check(self, step, alone=False):
        # every write reached the boxes, and reads with any one of them gone
        status = self.client("status")
        # each release words its own warnings; these say what is stored
        if not ("0 waiting to upload" in status and "1 box(es), 1 disk(s)\n" in status
                and "UNREACHABLE" not in status):
            raise Failed(f"{step}: not all stored:\n{status}")
        self.read_all(step)
        for box in self.boxes if alone else []:
            box.stop()
            try:
                self.read_all(f"{step}, {box.name} stopped")
            except Failed as failed:
                raise Failed(f"{step}, {box.name} stopped: {failed}") from None
            finally:
                box.start(box.version, self.versions[box.version])
            self.wait_up()
        for box in self.boxes:
            report = box.repair()
            stripes = report.pop("stripes")
            if not stripes or any(report.values()):
                raise Failed(f"{step}: {box.name} ({box.version}) repairing a whole store: "
                             f"{stripes} stripes, {report}")

    def lose_disk(self, lost, step):
        lost.stop()
        shutil.rmtree(lost.settings["data"])
        lost.start(lost.version, self.versions[lost.version])
        self.wait_up()
        others = [box for box in self.boxes if box is not lost]
        rebuilt = sum(box.repair()["rebuilt"] for box in others + [lost])
        if not rebuilt:
            raise Failed(f"{step}: {lost.name}'s disk was lost and no box rebuilt a piece")
        self.check(step)

    def stop(self):
        for box in self.boxes:
            box.stop()


def story(fleet):
    fleet.set_up()
    fleet.write("docs/first", 300_000)
    fleet.write("video/large", 3_000_000)
    fleet.check("all released")
    for number, box in enumerate(fleet.boxes):
        fleet.change(box, "this")
        step = f"{number + 1} of {BOXES} updated"
        fleet.write(f"docs/after-{number}", 100_000 + number)
        # written again over a file from before the update
        fleet.write("docs/first", 200_000 + number)
        fleet.check(step, alone=number == 0)
        if number == 0:
            # one new box's disk put back with released boxes in the fleet
            fleet.lose_disk(box, "a new box's disk lost beside released ones")
            fleet.lose_disk(fleet.boxes[1], "a released box's disk lost beside a new one")
    fleet.change(fleet.boxes[2], "released")
    fleet.write("docs/rolled-back", 150_000)
    fleet.check("one box rolled back", alone=True)
    fleet.client("sync")
    fleet.client("clean")
    fleet.check("after clean")


def main(released, this):
    versions = {"released": pathlib.Path(released).resolve(), "this": pathlib.Path(this).resolve()}
    shm = "/dev/shm" if os.path.isdir("/dev/shm") else None
    # side by side, each with its own disks and ports
    with concurrent.futures.ThreadPoolExecutor() as both:
        results = list(both.map(lambda client: one(shm, versions, client), ("released", "this")))
    for _, said in results:
        print(said)
    return 0 if all(ok for ok, _ in results) else 1


def one(shm, versions, client):
    with tempfile.TemporaryDirectory(dir=shm) as root:
        fleet = Fleet(pathlib.Path(root), versions, client)
        began = time.monotonic()
        try:
            story(fleet)
            return True, f"the {client} client: ok, {time.monotonic() - began:.1f} s"
        except (Failed, subprocess.TimeoutExpired) as failed:
            said = [f"the {client} client: FAILED: {failed}"]
            for box in fleet.boxes:
                log = box.dir / "log"
                if log.exists():
                    said.append(f"--- {box.name} ({box.version}), its log's end ---\n{log.read_text()[-1500:]}")
            return False, "\n".join(said)
        finally:
            fleet.stop()


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("usage: released.py <released bin dir> <this tree's bin dir>")
    sys.exit(main(*sys.argv[1:]))
