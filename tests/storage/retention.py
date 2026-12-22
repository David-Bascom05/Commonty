import textwrap

machine.start()
machine.wait_for_unit("commonty-retention.service")
machine.wait_for_unit("commonty-storage.service")
machine.wait_until_succeeds("test -S /run/commonty-retention/store.sock")

with subtest("storage helpers share one bounded memory and task budget"):
    for unit in ("commonty-storage", "commonty-retention", "commonty-retention-custodian", "commonty-retention-snapshots"):
        assert machine.succeed(f"systemctl show {unit}.service -p Slice --value").strip() == "commonty-storage.slice"
        assert "RAYON_NUM_THREADS=2" in machine.succeed(f"systemctl show {unit}.service -p Environment --value")
    limit = int(machine.succeed("systemctl show commonty-storage.slice -p MemoryMax --value").strip())
    ram = int(machine.succeed("awk '/MemTotal:/ {print $2 * 1024}' /proc/meminfo").strip())
    assert 0 < limit <= ram // 4
    assert machine.succeed("systemctl show commonty-storage.slice -p MemorySwapMax --value").strip() == "0"
    assert machine.succeed("systemctl show commonty-storage.slice -p TasksMax --value").strip() == "256"

with subtest("distinct authority UID owns every legacy alias and retained payload"):
    machine.succeed("test $(stat -c %U /data/storage) = commonty-retention")
    machine.succeed("test $(stat -c %U /data/storage/o/" + nix["owner"] + "/pieces/legacy) = commonty-retention")
    machine.fail("runuser -u commonty-storage -- cat /data/storage/o/" + nix["owner"] + "/pieces/legacy")
    machine.fail("runuser -u commonty-storage -- sh -c 'echo corrupt >/data/storage/o/" + nix["owner"] + "/pieces/legacy'")
    machine.fail("runuser -u commonty-storage -- rm -rf /data/storage/.retained-v1")
    machine.fail("runuser -u commonty-storage -- chmod -R u+w /data/storage")

script = r'''
import hashlib, json, socket, struct

def frame(s):
    def take(n):
        result=b""
        while len(result)<n:
            part=s.recv(n-len(result))
            assert part, "short retention response"
            result+=part
        return result
    n=struct.unpack("<Q", take(8))[0]
    return take(n)

def call(op, name="", body=b"", disk=0, **extra):
    request={"disk":disk,"op":op,"name":name,**extra}
    request=json.dumps(request).encode()
    with socket.socket(socket.AF_UNIX) as s:
        s.connect("/run/commonty-retention/store.sock")
        s.sendall(struct.pack("<Q",len(request))+request+struct.pack("<Q",len(body))+body)
        response=json.loads(frame(s)); result=frame(s)
    return response["error"], result

def ok(*args, **kwargs):
    error,body=call(*args,**kwargs)
    assert error is None,error
    return body

owner=OWNER
legacy="o/"+owner+"/pieces/legacy"
assert ok("Get",legacy)==b"legacy encrypted payload"
assert json.loads(ok("Capability")) is True
assert call("Put",".retained-v1/authority-key",b"malicious")[0]
assert call("Put","../escape",b"malicious")[0]
assert call("Delete",".retained-v1/bootstrapped")[0]
assert call("UnknownPurge","",b"")[0]

# Logical deletion never frees the retained payload; recovery works without
# a live name, and accounting remains authoritative after deletion.
name="o/"+owner+"/pieces/deleted"
ok("Put",name,b"retained unique encrypted content")
before=json.loads(ok("Usage"))
ok("Delete",name)
assert call("Get",name)[0]
versions=json.loads(ok("Versions"))
v=next(v for v in versions if v["name"]==name)
assert ok("Retained",name,digest=v["digest"])==b"retained unique encrypted content"
after=json.loads(ok("Usage"))
assert before["o/"+owner]["payload_bytes"]==after["o/"+owner]["payload_bytes"]

# The small second disk keeps a reserve even when ordinary storage asks for
# more space. Existing contents stay readable after refused admission.
ok("Put",legacy,b"original",disk=1)
error,_=call("Put","o/"+owner+"/pieces/too-large",b"x"*(20*1024*1024),disk=1)
assert error and "capacity" in error[1]
assert ok("Get",legacy,disk=1)==b"original"
assert json.loads(ok("Space",disk=1))[0] < 16*1024*1024

# A monotone policy is authority-owned; arbitrary ordinary deletion cannot
# erase it and a restart must retain it.
ok("Latch","o/"+owner+"/")
assert json.loads(ok("Protected","o/"+owner+"/")) is True
assert call("Delete",".retained-v1/policies")[0]
'''.replace("OWNER", repr(nix["owner"]))

machine.succeed("cat > /tmp/retention-checks.py <<'PY'\n" + textwrap.dedent(script) + "\nPY")
with subtest("ordinary service RPC cannot bypass archive retention or reserve"):
    machine.succeed("runuser -u commonty-storage -- python /tmp/retention-checks.py")

with subtest("retention authority and policy survive restart"):
    machine.succeed("systemctl restart commonty-retention.service")
    machine.wait_for_unit("commonty-retention.service")
    machine.wait_until_succeeds("test -S /run/commonty-retention/store.sock")
    machine.succeed("runuser -u commonty-storage -- python /tmp/retention-checks.py")

with subtest("root-owned ZFS snapshots cover complete storage scope and cannot be released by ordinary services"):
    machine.succeed("systemctl start commonty-retention-snapshots.service")
    snapshots = machine.succeed("zfs list -H -o name -t snapshot | grep @commonty-retained-").splitlines()
    assert len(snapshots) == 2, snapshots
    for snapshot in snapshots:
        machine.succeed("zfs holds -H " + snapshot + " | grep commonty:retention")
        machine.fail("runuser -u commonty-storage -- zfs release commonty:retention " + snapshot)
        machine.fail("runuser -u commonty-retention -- zfs destroy " + snapshot)
    # Content coverage permits replacement immediately; elapsed host time is
    # irrelevant. Both old and deleted versions exist in the next held view.
    machine.succeed("systemctl start commonty-retention-snapshots.service")
    latest = machine.succeed("zfs list -H -o name -t snapshot | grep @commonty-retained-").splitlines()
    assert len(latest) == 2, latest
    assert set(snapshots).isdisjoint(latest)
    machine.succeed("runuser -u commonty-storage -- python /tmp/retention-checks.py")

with subtest("missing capture evidence keeps the previous held snapshot recoverable"):
    primary = next(s for s in latest if s.startswith("retention/data@"))
    snapshot_root = "/data/.zfs/snapshot/" + primary.split("@", 1)[1] + "/storage"
    # Model a buggy retention release omitting the name/version reference.
    # Snapshot cleanup must detect the missing payload independently.
    damage = r'''
import pathlib
root=pathlib.Path("/data/storage/.retained-v1/names")
for mapping in root.iterdir():
    if (mapping/"name").read_text().endswith("/pieces/deleted"):
        for version in mapping.iterdir():
            if version.name!="name": version.unlink()
'''
    machine.succeed("python - <<'PY'\n" + damage + "\nPY")
    machine.succeed("systemctl start commonty-retention-snapshots.service")
    machine.succeed("zfs holds -H " + primary + " | grep commonty:retention")
    machine.succeed("find " + snapshot_root + "/.retained-v1/names -type f -exec grep -l 'retained unique encrypted content' '{}' +")
    machine.fail("runuser -u commonty-storage -- ls " + snapshot_root)
    # Recapture via the ordinary bounded protocol repairs the interrupted
    # inventory; no mutable privileged direct restoration is needed.
    machine.succeed("runuser -u commonty-storage -- python /tmp/retention-checks.py")

with subtest("root custodian signs only after held snapshot coverage and owns the signing identity"):
    # A signed test fixture is installed as a privileged setup action. Logical
    # publication still goes through the ordinary RPC so archive capture runs.
    fixture_setup = r'''
import json,pathlib
fixture=json.loads(pathlib.Path("/etc/retention-fixture.json").read_text())
path=pathlib.Path("/data/storage")/fixture["pin_path"]
path.parent.mkdir(parents=True,exist_ok=True)
path.write_text(json.dumps(fixture["pins"],separators=(",",":")))
'''
    machine.succeed("python - <<'PY'\n" + fixture_setup + "\nPY")
    publish = script + r'''
fixture=json.load(open("/etc/retention-fixture.json"))
ok("Put",fixture["piece_name"],bytes(fixture["piece_bytes"]))
ok("Put",fixture["name"],bytes(fixture["body"]))
receipt=json.loads(ok("Receipt",fixture["name"],offset=1))
assert receipt["commit"]==list(bytes.fromhex(fixture["pins"]["digest"]))
assert receipt["authority"]==json.loads(ok("AuthorityKey"))
assert len(receipt["signature"])==64
'''
    machine.succeed("cat >/tmp/custodian-publish.py <<'PY'\n" + publish + "\nPY")
    machine.succeed("chown -R commonty-retention:commonty-retention /data/storage/.retained-v1/pins")
    machine.succeed("runuser -u commonty-storage -- python /tmp/custodian-publish.py")
    held_before = machine.succeed("zfs list -H -o name -t snapshot | sort")
    read_queries = script.split("owner=", 1)[0] + r'''
fixture=json.load(open("/etc/retention-fixture.json"))
for _ in range(3):
    assert json.loads(ok("Receipt",fixture["name"],offset=1))["commit"]==list(bytes.fromhex(fixture["pins"]["digest"]))
    assert call("Expiry",fixture["name"])[0], "unretired commitment unexpectedly expired"
'''
    machine.succeed("cat >/tmp/custodian-read-queries.py <<'PY'\n" + read_queries + "\nPY")
    machine.succeed("runuser -u commonty-storage -- python /tmp/custodian-read-queries.py")
    assert machine.succeed("zfs list -H -o name -t snapshot | sort") == held_before, "read-only queries created snapshots"
    machine.fail("test -e /data/storage/.retained-v1/authority-key")
    machine.fail("runuser -u commonty-retention -- ls /var/lib/commonty-retention-custodian")
    # The root-held view is sufficient even if a faulty daemon subsequently
    # removes its own copy and reference index. No new receipt may cover that.
    damage = r'''
import hashlib,json,pathlib
f=json.loads(pathlib.Path("/etc/retention-fixture.json").read_text())
root=pathlib.Path("/data/storage")
(root/f["piece_name"]).unlink()
for mapping in (root/".retained-v1/names").iterdir():
    if (mapping/"name").read_text()==f["piece_name"]:
        (mapping/f["piece_digest"]).unlink()
'''
    machine.succeed("python - <<'PY'\n" + damage + "\nPY")
    reject = script + r'''
fixture=json.load(open("/etc/retention-fixture.json"))
assert call("Receipt",fixture["name"],offset=1)[0]
'''
    machine.succeed("cat >/tmp/custodian-reject.py <<'PY'\n" + reject + "\nPY")
    machine.succeed("runuser -u commonty-storage -- python /tmp/custodian-reject.py")
    machine.succeed("find /data/.zfs/snapshot -path '*/storage/s/*/pieces/*' -type f -exec grep -l 'root custodian must snapshot' '{}' +")
    machine.succeed("runuser -u commonty-storage -- python /tmp/custodian-publish.py")
    held_before = machine.succeed("zfs list -H -o name -t snapshot | sort")
    read_queries = script.split("owner=", 1)[0] + r'''
fixture=json.load(open("/etc/retention-fixture.json"))
for _ in range(3):
    assert json.loads(ok("Receipt",fixture["name"],offset=1))["commit"]==list(bytes.fromhex(fixture["pins"]["digest"]))
    assert call("Expiry",fixture["name"])[0], "unretired commitment unexpectedly expired"
'''
    machine.succeed("cat >/tmp/custodian-read-queries.py <<'PY'\n" + read_queries + "\nPY")
    machine.succeed("runuser -u commonty-storage -- python /tmp/custodian-read-queries.py")
    assert machine.succeed("zfs list -H -o name -t snapshot | sort") == held_before, "read-only queries created snapshots"

with subtest("interrupted migration is restartable and old raw writers remain denied"):
    machine.succeed("systemctl stop commonty-storage.service commonty-retention.service")
    machine.succeed("rm /data/storage/.retention-isolated-v1")
    # Reproduce the durable state left after a crash partway through chown.
    machine.succeed("chown commonty-storage:commonty-storage /data/storage/o/" + nix["owner"] + "/pieces/legacy")
    machine.succeed("systemctl start commonty-retention.service commonty-storage.service")
    machine.wait_for_unit("commonty-retention.service")
    machine.succeed("test $(stat -c %U /data/storage/o/" + nix["owner"] + "/pieces/legacy) = commonty-retention")
    machine.fail("runuser -u commonty-storage -- sh -c 'echo old-writer >/data/storage/o/" + nix["owner"] + "/pieces/legacy'")
    machine.succeed("runuser -u commonty-storage -- python /tmp/retention-checks.py")
