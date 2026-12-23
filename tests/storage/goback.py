# A box on 0.46 with files, updated in place, more files, then back to 0.46:
# every file, old and new, is read and new ones are taken; then forward again.
# Then the power cut at points of the handing over, after which the box boots
# 0.46 (as it was installed) and must read everything
import json
import re
import time
from typing import Any, cast

boxes = cast(dict[str, dict[str, Any]], nix["boxes"])
relay = str(nix["relay"])
box = a1
ENV = "COMMONTY_STORAGE_DIR=/tmp/dev"
CLIENT = f"{ENV} /etc/older/bin/commonty-storage"
files: list[str] = []
report: list[str] = []


def note(line):
    report.append(line)
    print("RESULT:", line)


def serve():
    box.execute("systemctl reset-failed")
    box.execute("systemctl start commonty-storage")
    if box.execute("for i in $(seq 120); do ss -ltn | grep -q ':7480 ' && exit 0; sleep 2; done; exit 1", timeout=600)[0]:
        note("THE SERVER DOES NOT LISTEN")
        journal()


def put(n, when):
    for _ in range(n):
        f = f"{when}{len(files)}"
        laptop.succeed(f"head -c 300000 /dev/urandom > /tmp/{f}")
        ok = laptop.execute(f"timeout 300 env {CLIENT} put /tmp/{f} {f} 2>&1")
        sync = laptop.execute(f"timeout 300 env {CLIENT} sync 2>&1")
        if ok[0] or sync[0]:
            note(f"{when}: {f} not taken: put {ok[0]}, sync {sync[0]}: {sync[1].strip()[-600:]!r}")
            return
        files.append(f)
    note(f"{when}: took {n} new files")


def reads(when):
    # through a copy of the device's state without its cache: a copy the device
    # holds proves nothing about the box
    def get(f):
        laptop.execute("rm -rf /tmp/reader /tmp/out && cp -a /tmp/dev /tmp/reader && find /tmp/reader/cache -type f -delete")
        return laptop.execute(f"timeout 300 env COMMONTY_STORAGE_DIR=/tmp/reader /etc/older/bin/commonty-storage get {f} /tmp/out 2>&1 && cmp /tmp/{f} /tmp/out")

    bad = {f: got[1] for f in files if (got := get(f))[0]}
    if bad:
        first = "; ".join(f"{f}: {e.strip()[-200:]!r}" for f, e in list(bad.items())[:2])
        note(f"{when}: at first {len(bad)} of {len(files)} did not read ({first})")
        time.sleep(90)
        bad = {f: got[1] for f in bad if (got := get(f))[0]}
    note(f"{when}: {len(files) - len(bad)} of {len(files)} files read" + (f"; NOT: {' '.join(bad)}" if bad else ""))


def owners(when):
    print(f"OWNERS {when}:")
    print(box.succeed("cd /data && find . -printf '%y %m %u:%g\\n' | sort | uniq -c"))


def pieces():
    return set(box.succeed("cd /data/storage && find o -path '*/pieces/*' -type f").split())


def unreadable(when):
    # what the 0.46 service's user cannot open, asked of the kernel as that user
    out = box.succeed(
        "cd /data/storage && find . -type f | wc -l && "
        "find . -type f -print0 | xargs -0 -r -n1 sh -c '"
        "runuser -u commonty-storage -- test -r \"$0\" || echo \"$0\"' | wc -l"
    ).split()
    note(f"{when}: commonty-storage cannot read {out[1]} of {out[0]} files under /data/storage")


def journal():
    print(box.execute("journalctl -u commonty-storage -u commonty-retention --no-pager -o cat | tail -30")[1])


def forward():
    print(box.execute(f"{NEXT}/bin/switch-to-configuration test 2>&1", timeout=1800)[1])
    serve()
    assert "commonty-retention.service" in box.succeed("systemctl list-units --no-legend 'commonty-*'"), "not updated"


def back():
    print(box.execute("/run/booted-system/bin/switch-to-configuration test 2>&1", timeout=1800)[1])
    serve()
    assert "commonty-retention.service" not in box.succeed("systemctl list-units --no-legend 'commonty-*'"), "not back"


for m in [box, cloud, laptop]:
    m.start()
box.wait_for_unit("test-pool.service", timeout=900)
box.wait_for_unit("test-tpm-key.service", timeout=900)
tpm = box.succeed("cat /var/lib/commonty/box-key.spki").strip()
# the newer system, which only the older one names
NEXT = box.succeed("readlink -f /etc/next").strip()
UNIT = f"{NEXT}/etc/systemd/system/commonty-retention.service"
worker_boxes = json.dumps({"a1": {"tpm": tpm}})
cloud.wait_for_unit("multi-user.target", timeout=900)
cloud.succeed(f"echo BOXES='{worker_boxes}' > /run/storage-worker.env")
cloud.succeed(f"echo {nix['workers']['new']} > /run/storage-worker.version", "systemctl start storage-worker")
cloud.wait_for_open_port(8787, timeout=600)
serve()

b = boxes["a1"]
vouch = tpm.replace("+", "-").replace("/", "_").rstrip("=")
laptop.wait_for_unit("multi-user.target", timeout=900)
laptop.succeed(
    f"echo {nix['recovery']} | {CLIENT} init --recover -",
    f"{CLIENT} worker {nix['workerKey']}",
    f"{CLIENT} boxes add 'net:{b['key']}?direct=http://{b['ip']}:7480&relay={relay}&tpm={vouch}' --region {b['region']} --home {b['homeName']} --name a1",
    f"{CLIENT} sync",
)

with subtest("on 0.46"):
    put(3, "old")
    reads("on 0.46")
    owners("on 0.46")
# the power cut inside the handing over: the unit's own script, run by the real
# switch, stops at the point, and the box loses power there, the pool's writes
# made durable first (the most a cut can leave behind)
CUTS = {
    "before the layout is prepared": (r"/commonty-retention --config \S+ prepare$", None),
    "prepared, nothing handed over": (r"chown -R commonty-retention:commonty-retention /data/storage$", None),
    "half the files handed over": (
        r"chown -R commonty-retention:commonty-retention /data/storage$",
        "n=0; FIND /data/storage -print0 | while IFS= read -r -d '' f; do n=$((n+1)); "
        'if [ $((n % 2)) = 1 ]; then CHOWN -h commonty-retention:commonty-retention "$f"; fi; done',
    ),
    # chown -R changes a folder after what is in it
    "a folder's pieces handed over, not the folder": (
        r"chown -R commonty-retention:commonty-retention /data/storage$",
        "FIND /data/storage/o -type f -path '*/pieces/*' -exec CHOWN commonty-retention:commonty-retention {} +",
    ),
    "handed over, not yet marked": (r"touch /data/storage/\.retention-isolated-v1$", None),
    "marked": (r"chown -R commonty-storage:commonty-storage /data/storage-state$", None),
}

for name, (before, first) in CUTS.items():
    with subtest(f"power cut: {name}"):
        held = pieces()
        script = box.succeed(f"sed -n 's/^ExecStartPre=+//p' {UNIT}").strip()
        lines = box.succeed(f"cat {script}").splitlines()
        sleep = box.succeed("readlink -f $(command -v sleep)").strip()
        cut = f": > /run/cut-here; exec {sleep} 3600"
        at = [i for i, line in enumerate(lines) if re.search(before, line.strip().replace("'", ""))]
        assert at, (name, lines)
        if first:
            # the unit's own PATH is short
            for tool in ("find", "chown"):
                first = first.replace(tool.upper(), box.succeed(f"readlink -f $(command -v {tool}) | sed 's/coreutils$/{tool}/'").strip())
        lines[at[0]:at[0]] = ([first] if first else []) + [cut]
        box.succeed("cat > /root/cut.sh <<'END'\n" + "\n".join(lines) + "\nEND", "chmod +x /root/cut.sh")
        box.succeed(
            "mkdir -p /run/systemd/system/commonty-retention.service.d",
            "printf '[Service]\\nExecStartPre=\\nExecStartPre=+/root/cut.sh\\n' > /run/systemd/system/commonty-retention.service.d/cut.conf",
        )
        box.execute(f"{NEXT}/bin/switch-to-configuration test >&2 &", check_return=False)
        box.wait_for_file("/run/cut-here", timeout=900)
        box.succeed("zpool sync")
        box.crash()
        box.start()
        box.wait_for_unit("test-pool.service", timeout=900)
        box.wait_for_unit("test-tpm-key.service", timeout=900)
        serve()
        owners(f"0.46 after a cut: {name}")
        unreadable(f"0.46 after a cut: {name}")
        reads(f"0.46 after a cut: {name}")
        time.sleep(60)  # several repair rounds
        gone = held - pieces()
        note(f"0.46 after a cut: {name}: {len(gone)} of {len(held)} pieces gone from the disk")
        put(1, "cut")

with subtest("forward"):
    forward()
    owners("after the update")
    reads("after the update")
    put(3, "new")
    reads("after the update, with the new ones")
with subtest("back to 0.46"):
    back()
    owners("back on 0.46")
    unreadable("back on 0.46")
    reads("back on 0.46")
    put(2, "back")
    journal()
with subtest("forward again"):
    forward()
    reads("forward again")
    put(1, "again")

print("\n".join(["REPORT"] + report))
failed = [r for r in report if re.search(r"NOT|not taken|[1-9]\d* of \d+ pieces gone", r)]
assert not failed, "\n".join(failed)
