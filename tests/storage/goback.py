# A box on 0.46 with files, updated in place, more files, then back to 0.46:
# every file, old and new, is read and new ones are taken; then forward again.
# Then the power cut at points of the handing over, after which the box boots
# 0.46 (as it was installed) and must read everything
import json
import re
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
            note(f"{when}: {f} NOT TAKEN: {ok[1][-300:]} {sync[1][-300:]}")
            return
        files.append(f)
    note(f"{when}: took {n} new files")


def reads(when):
    bad = []
    for f in files:
        # a copy the device holds proves nothing about the box
        laptop.execute(f"rm -rf /tmp/dev/cache /tmp/out")
        got = laptop.execute(f"timeout 300 env {CLIENT} get {f} /tmp/out 2>&1 && cmp /tmp/{f} /tmp/out")
        if got[0]:
            bad.append(f)
    note(f"{when}: {len(files) - len(bad)} of {len(files)} files read" + (f"; NOT: {' '.join(bad)}" if bad else ""))


def owners(when):
    print(f"OWNERS {when}:")
    print(box.succeed("cd /data && find . -maxdepth 4 -printf '%M %u:%g %p\\n' | head -60"))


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
    print(box.execute("/etc/next/bin/switch-to-configuration test 2>&1")[1])
    serve()


def back():
    print(box.execute("/run/booted-system/bin/switch-to-configuration test 2>&1")[1])
    serve()


for m in [box, cloud, laptop]:
    m.start()
box.wait_for_unit("test-pool.service", timeout=900)
box.wait_for_unit("test-tpm-key.service", timeout=900)
tpm = box.succeed("cat /var/lib/commonty/box-key.spki").strip()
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

# the power cut inside the handing over, the pool's writes made durable first:
# the most a cut can leave behind. Put into the unit's own script, which is run
# by the real switch
CUT = "zpool sync; echo o > /proc/sysrq-trigger; sleep 600"
CUTS = {
    "before the layout is prepared": (r"/commonty-retention --config \S+ prepare$", None),
    "prepared, nothing handed over": (r"chown -R commonty-retention:commonty-retention /data/storage$", None),
    "half the files handed over": (
        r"chown -R commonty-retention:commonty-retention /data/storage$",
        "find /data/storage | awk 'NR % 2' | tr '\\n' '\\0' | xargs -0 chown -h commonty-retention:commonty-retention",
    ),
    "handed over, not yet marked": (r"touch /data/storage/\.retention-isolated-v1$", None),
    "marked": (r"chown -R commonty-storage:commonty-storage /data/storage-state$", None),
}
UNIT = "/etc/next/etc/systemd/system/commonty-retention.service"

for name, (before, first) in CUTS.items():
    with subtest(f"power cut: {name}"):
        script = box.succeed(f"sed -n 's/^ExecStartPre=+//p' {UNIT}").strip()
        lines = box.succeed(f"cat {script}").splitlines()
        at = [i for i, line in enumerate(lines) if re.search(before, line.strip().replace("'", ""))]
        assert at, (name, lines)
        lines[at[0]:at[0]] = ([first] if first else []) + [CUT]
        box.succeed("cat > /root/cut.sh <<'END'\n" + "\n".join(lines) + "\nEND", "chmod +x /root/cut.sh")
        box.succeed(
            "mkdir -p /run/systemd/system/commonty-retention.service.d",
            "printf '[Service]\\nExecStartPre=\\nExecStartPre=+/root/cut.sh\\n' > /run/systemd/system/commonty-retention.service.d/cut.conf",
        )
        box.execute("/etc/next/bin/switch-to-configuration test >&2 &", check_return=False)
        box.wait_for_shutdown()
        box.start()
        box.wait_for_unit("test-pool.service", timeout=900)
        box.wait_for_unit("test-tpm-key.service", timeout=900)
        serve()
        owners(f"0.46 after a cut: {name}")
        unreadable(f"0.46 after a cut: {name}")
        reads(f"0.46 after a cut: {name}")
        put(1, "cut")
        forward()
        reads(f"forward after a cut: {name}")
        put(1, "after")
        back()
        reads(f"back again after a cut: {name}")

print("\n".join(["REPORT"] + report))
