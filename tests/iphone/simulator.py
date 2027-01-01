#!/usr/bin/env python3
"""The iPhone app in Apple's simulator, on a Mac with Xcode: installed, opened,
then walked through its screens with made-up data (app/tauri/src/walk.rs), a
picture of each step kept.
  python3 tests/iphone/simulator.py <Commonty.app> <folder for the pictures>
A simulator of its own is made for the run and deleted after it. What only a
real iPhone can show is not tested here: the Secure Enclave, backup while the
phone is locked, battery use."""
import json
import os
import subprocess
import sys
import threading
import time
from pathlib import Path

APP_ID = "org.commonty.app"
PHONE = "iPhone 17"
# the first start of a new simulator is slow; the walk ends by itself before this
OPENS, WALKS = 300, 2400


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
        runtime, phone = newest(json.loads(simctl("list", "runtimes", "--json", capture_output=True).stdout))
        self.pictures = Path(pictures)
        self.pictures.mkdir(parents=True, exist_ok=True)
        self.id = simctl("create", "commonty-test", phone["identifier"], runtime["identifier"], capture_output=True).stdout.strip()
        print(f"simulator: {phone['name']}, iOS {runtime['version']}", flush=True)
        simctl("bootstatus", self.id, "-b", stdout=subprocess.DEVNULL)

    def gone(self):
        subprocess.run(["xcrun", "simctl", "shutdown", self.id], check=False, timeout=120)
        subprocess.run(["xcrun", "simctl", "delete", self.id], check=False, timeout=120)

    def picture(self, name):
        simctl("io", self.id, "screenshot", "--type=png", self.pictures / f"{name}.png", stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def run(self, *args, most, each=lambda line: None, env=None):
        """The app started with these arguments until it ends: what it wrote.
        A picture it asks for (walk.rs, `shot`) is taken while it waits"""
        data = Path(simctl("get_app_container", self.id, APP_ID, "data", capture_output=True).stdout.strip())
        wanted = data / "tmp/walk-shot"
        said = []
        p = subprocess.Popen(["xcrun", "simctl", "launch", "--console", "--terminate-running-process", self.id, APP_ID, *args], text=True, errors="replace",
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=os.environ | {f"SIMCTL_CHILD_{k}": v for k, v in (env or {}).items()})

        def read():
            for line in p.stdout:
                said.append(line.rstrip("\n"))
                print(line, end="", flush=True)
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
        reader.join(10)
        return said


def main(app, pictures):
    phone = Phone(pictures)
    try:
        simctl("install", phone.id, app)
        if not any(l.startswith("smoke: the page loaded") for l in phone.run("--smoke", most=OPENS)):
            raise SystemExit("the app did not open")
        # as a person opens it: the screen it begins with, from the real device
        simctl("launch", "--terminate-running-process", phone.id, APP_ID)
        time.sleep(8)
        phone.picture("opened")
        said = phone.run("--walk", most=WALKS, env={"WALK_SHOT": "1"} | {k: v for k, v in os.environ.items() if k.startswith("WALK_")})
        until = os.environ.get("WALK_UNTIL")
        held = (lambda l: l == f"walk: stopped after {until} (WALK_UNTIL)") if until else (lambda l: l.endswith(" screens, no errors"))
        if not any(l.startswith("walk: ") and held(l) for l in said):
            raise SystemExit("the walk did not pass")
    finally:
        phone.gone()


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(*sys.argv[1:])
