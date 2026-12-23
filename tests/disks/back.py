#!/usr/bin/env python3
"""os/base/disks/back.sh against stand-ins for zfs and systemd: which disks it
touches, what it runs and when it leaves one out. ZFS itself is the disk-back
VM test's."""

import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

SCRIPT = pathlib.Path(sys.argv[1]).resolve()

# every stand-in logs its call; `world` holds what they answer from
FAKE = """#!BASH
w=$WORLD
name=${0##*/}
echo "$name $*" >>"$w/calls"
case "$name $1" in
  "zpool import")
    [ ! -e "$w/import-fails" ] || exit 1
    pool=${@: -1}
    mkdir -p "$w/kstat/$pool" && echo ONLINE >"$w/kstat/$pool/state" ;;
  "zfs get") cat "$w/keystatus" ;;
  "zfs load-key") [ -s "${3#file://}" ] || exit 1; echo available >"$w/keystatus" ;;
  "systemctl is-active") [ -e "$w/mounted" ] ;;
  "systemctl start") touch "$w/mounted" ;;
  "lsblk -nrpo") printf '%s\\n' "${@: -1}" "${@: -1}-part1" ;;
  "key "*) echo secret >"$w/keys/$1.key" ;;
esac
if [ "$name" = systemd-run ]; then
  case "$*" in
    *"zpool clear"*) [ -e "$w/clear-fails" ] || echo ONLINE >"$w/kstat/${@: -1}/state" ;;
    *"zpool scrub"*) ;;
    # the write that shows a disk answers; the last word is its mark
    *) [ -e "$w/dead" ] || : >"${@: -1}" ;;
  esac
fi
"""


class Box:
    def __init__(self, state=None, key="available", disk=True, mounted=True):
        self.dir = pathlib.Path(tempfile.mkdtemp())
        for sub in ("bin", "kstat", "keys", "state"):
            (self.dir / sub).mkdir()
        for name in ("zpool", "zfs", "systemctl", "systemd-run", "lsblk", "key"):
            (self.dir / "bin" / name).write_text(FAKE.replace("BASH", shutil.which("bash")))
            (self.dir / "bin" / name).chmod(0o755)
        self.disk = self.dir / "disk"
        if disk:
            self.disk.touch()
        if state:
            self.set(state)
        (self.dir / "keystatus").write_text(key + "\n")
        if mounted:
            (self.dir / "mounted").touch()

    def set(self, state):
        (self.dir / "kstat/data0").mkdir(exist_ok=True)
        (self.dir / "kstat/data0/state").write_text(state + "\n")

    def run(self):
        (self.dir / "calls").write_text("")
        env = dict(
            os.environ,
            PATH=f"{self.dir / 'bin'}:{os.environ['PATH']}",
            WORLD=str(self.dir),
            STATE=str(self.dir / "state"),
            KSTAT=str(self.dir / "kstat"),
            KEYS=str(self.dir / "keys"),
            KEY_COMMAND=str(self.dir / "bin/key"),
            UNITS="a.service b.service",
            WAIT="1",
            SETTLE="0",
        )
        subprocess.run(["bash", "-euo", "pipefail", str(SCRIPT), f"data0={self.disk}"], env=env, check=True)
        calls = (self.dir / "calls").read_text()
        # nothing that could harm a disk, whatever the case
        for never in ("zpool create", "zpool labelclear", "zpool import -f", " -f ", "zpool export", "zpool destroy"):
            assert never not in calls, calls
        return calls

    def note(self):
        path = self.dir / "state/data0.note"
        return path.read_text() if path.exists() else ""


RESTARTED = "systemctl try-restart a.service b.service"

# a whole pool is left alone
box = Box("ONLINE")
calls = box.run()
assert "zpool" not in calls and RESTARTED not in calls, calls

# a disk something else finished taking back is served too
box = Box("ONLINE")
(box.dir / "state/data0.note").write_text("held")
assert RESTARTED in box.run() and box.note() == ""

# a disk that is not there is never looked for elsewhere
for state in ("SUSPENDED", None):
    box = Box(state, disk=False)
    assert box.run() == ""

# suspended, its disk back: cleared, then served again
box = Box("SUSPENDED")
calls = box.run()
assert "zpool clear data0" in calls and "zpool import" not in calls and RESTARTED in calls, calls
# apart: nothing waits for a scrub of a disk that may be pulled again
assert any(c.startswith("systemd-run") and "--no-block" in c and "zpool scrub data0" in c for c in calls.splitlines()), calls

# ZFS will not let go: said, and nothing restarted
box = Box("SUSPENDED")
(box.dir / "clear-fails").touch()
calls = box.run()
assert RESTARTED not in calls and "a restart of the box" in box.note(), calls

# ZFS says it is whole, and the disk answers nothing: not back
box = Box("SUSPENDED")
(box.dir / "dead").touch()
calls = box.run()
assert RESTARTED not in calls and "zpool scrub" not in calls and "does not answer" in box.note(), calls

# not imported: from its own disk alone, unlocked, and the key not kept
box = Box(None, key="unavailable", mounted=False)
calls = box.run()
assert f"zpool import -N -d {box.disk} -d {box.disk}-part1 data0" in calls, calls
assert "zfs load-key" in calls and "systemctl start disks-data0.mount" in calls and RESTARTED in calls, calls
assert not list((box.dir / "keys").iterdir()) and box.note() == ""

# a disk that holds no such pool is only reported
box = Box(None, mounted=False)
(box.dir / "import-fails").touch()
calls = box.run()
assert RESTARTED not in calls and "cannot be imported" in box.note(), calls

# one that keeps coming and going is left out
box = Box("SUSPENDED")
for _ in range(3):
    assert "zpool clear data0" in box.run()
    box.set("SUSPENDED")
calls = box.run()
assert "zpool clear" not in calls and RESTARTED not in calls and "left out" in box.note(), calls
print("disk-back: ok")
