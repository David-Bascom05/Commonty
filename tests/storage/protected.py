# A recovered account over three boxes in three homes: best effort until the
# owner's devices protect it, then protected, one piece in each home. With a
# home gone the policy holds: a new device sees the boxes' latch, reads
# everything, and a save waits for a protected commit instead of landing
# best effort.
#
# How the three homes are known here: from the owner's pins (protect-home, in
# device below) and nothing else. The Worker signs regions only, and these
# boxes are in three networks that meet only through the relay, so no box ever
# sees another directly and all three are in the shared unknown home
# (docs/design/addresses.md, Homes). Protection counts the pins, which
# override whatever is observed.
import json
from typing import Any, cast

named = {"a1": a1, "b1": b1, "b2": b2}
boxes = cast(dict[str, dict[str, Any]], nix["boxes"])
relay = str(nix["relay"])
owner = str(nix["owner"])
pinned = {1: "NA-US-northeast", 2: "EU-DE", 3: "AS-JP"}
tpm: dict[str, str] = {}


def spec(name):
    b = boxes[name]
    direct = f"direct=http://{b['ip']}:7480&" if b["home"] == 1 else ""
    vouch = tpm[name].replace("+", "-").replace("/", "_").rstrip("=")
    return f"'net:{b['key']}?{direct}relay={relay}&tpm={vouch}'"


def device(d, only=None):
    env = f"COMMONTY_STORAGE_DIR={d}"
    laptop.succeed(f"echo {nix['recovery']} | {env} commonty-storage init --recover -")
    laptop.succeed(f"{env} commonty-storage worker {nix['workerKey']}")
    mine = {n: b for n, b in boxes.items() if only is None or n in only}
    for name, b in mine.items():
        laptop.succeed(
            f"{env} commonty-storage boxes add {spec(name)} "
            f"--region {b['region']} --home {b['homeName']} --name {name}"
        )
    # add the boxes, then sync (as init --recover says); the owner pins each home
    laptop.succeed(f"{env} commonty-storage sync")
    for name, b in mine.items():
        laptop.succeed(f"{env} commonty-storage protect-home {name} {pinned[b['home']]} house{b['home']}")
    return env


def held(name):
    out = named[name].succeed(f"cd /data/storage/o/{owner} 2>/dev/null && find pieces -type f || true")
    return set(out.split())


start_all()
for name, m in named.items():
    m.wait_for_unit("test-tpm-key.service")
    m.wait_for_unit("test-pool.service")
    tpm[name] = m.succeed("cat /var/lib/commonty/box-key.spki").strip()
worker_boxes = json.dumps({n: {"tpm": t} for n, t in tpm.items()})
cloud.succeed(f"echo BOXES='{worker_boxes}' > /run/storage-worker.env", "systemctl start storage-worker")
cloud.wait_for_open_port(8787)
for m in named.values():
    m.succeed("systemctl start commonty-storage")
    m.wait_for_open_port(7480)
cloud.wait_until_succeeds("test $(journalctl -u storage-worker | grep -c 'connected ') -ge 3", timeout=120)

with subtest("a recovered account with no latch on any box is best effort"):
    device("/root/.local/share/commonty-storage")
    # each box up, in the region the Worker signed, and in no home it named
    lines = "\\|".join(f"box {n} ({pinned[b['home']]} / unknown): up" for n, b in boxes.items())
    laptop.wait_until_succeeds(
        f"commonty-storage status 2>&1 | tee /dev/stderr | grep -c '{lines}' | grep -qx 3",
        timeout=120,
    )
    assert "BEST EFFORT" in laptop.succeed("commonty-storage status")

with subtest("three homes: the account becomes protected, one piece in each home"):
    laptop.succeed("head -c 3000000 /dev/urandom > /tmp/movie")
    laptop.succeed("commonty-storage put /tmp/movie movie", "commonty-storage sync")
    laptop.wait_until_succeeds(
        "commonty-storage protect 2>&1 | tee /dev/stderr | grep -q '\"current_protected\":true'", timeout=180
    )
    status = laptop.succeed("commonty-storage status")
    assert "BEST EFFORT" not in status and "PROTECTED POLICY" not in status, status
    pieces = {n: held(n) for n in named}
    stripes: dict[str, set[str]] = {}
    for n, ps in pieces.items():
        for p in ps:
            stripes.setdefault(p.rsplit(".", 1)[0], set()).add(n)
    assert stripes and all(len(on) == 3 for on in stripes.values()), pieces

with subtest("a home gone: never best effort again, reads go on, a save waits"):
    b2.succeed("systemctl stop commonty-storage")
    # a new device reaching only the two homes left
    reader = device("/tmp/reader", only=["a1", "b1"])
    status = laptop.succeed(f"{reader} commonty-storage status")
    assert "BEST EFFORT" not in status, status
    laptop.succeed(f"{reader} commonty-storage get movie /tmp/out-movie", "cmp /tmp/movie /tmp/out-movie")
    laptop.succeed("head -c 1000000 /dev/urandom > /tmp/later")
    # its pieces go home-safe (1+1 over the two homes left), and the save
    # waits for a protected recovery commit instead of counting as one
    out = laptop.succeed("commonty-storage put /tmp/later later 2>&1")
    assert "RECOVERY COMMIT PENDING" in out, out
    status = laptop.succeed("commonty-storage status")
    assert "BEST EFFORT" not in status and "PROTECTED POLICY" in status, status
