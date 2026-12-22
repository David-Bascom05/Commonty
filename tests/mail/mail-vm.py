import json

start_all()
cloud.wait_for_open_port(8790)
box.wait_for_unit("multi-user.target")

helper = f"cd {nix['service']} && node helper.mjs http://localhost:8790"
cloud.succeed(f"{helper} publish")

# the box's key, named by the member's device as one of its fetchers
box.succeed("mkdir -p /var/lib/box")
box_key = box.succeed("commonty-mail-box key").strip()
cloud.succeed(f"{helper} fetchers {box_key}")
box.succeed(f"echo '{nix['account']} {nix['space']}' > /var/lib/box/accounts")

# a message from outside: a header block, then 3 MiB marked in plain text
cloud.succeed(
    "node -e \"const b = Buffer.alloc(3 * 1024 * 1024, 0).map((_, i) => (i * 7) % 256); "
    "process.stdout.write(Buffer.concat([Buffer.from('From: Shop <shop@example.net>\\r\\nSubject: Your order\\r\\n\\r\\nVM-PLAINTEXT-MARKER '), b]))\" > /tmp/msg.eml"
)
out = json.loads(cloud.succeed(
    "curl -sf -X POST --data-binary @/tmp/msg.eml -H 'x-to: Ann@commonty.org' -H 'x-from: shop@example.net' localhost:8790/test/email"
))
assert out["rejected"] is None, out
bounced = json.loads(cloud.succeed(
    "curl -sf -X POST --data-binary @/tmp/msg.eml -H 'x-to: nobody@commonty.org' -H 'x-from: shop@example.net' localhost:8790/test/email"
))
assert bounced["rejected"] == "No such address here", bounced
held = json.loads(cloud.succeed(f"{helper} list"))
assert len(held) == 1 and held[0]["pieces"] == 4, held

# the box takes it; its acknowledgement alone never drops it from the hold
# (workers/mail/worker.js, mayDrop): only the member's device does, once the
# copy is admitted to storage
box.systemctl("start commonty-mail")
box.wait_until_succeeds(f"ls /var/lib/box/store/o/{nix['space']}/mail/ | grep -q .", timeout=60)
box.wait_until_succeeds("journalctl -u commonty-mail | grep -q 'acknowledged 1'", timeout=60)
assert [m["id"] for m in json.loads(cloud.succeed(f"{helper} list"))] == [held[0]["id"]]
name = box.succeed(f"ls /var/lib/box/store/o/{nix['space']}/mail/").strip()
assert name.startswith(held[0]["id"] + "."), name
assert json.loads(cloud.succeed(f"{helper} ack {held[0]['id']}")) == {"dropped": True}
assert json.loads(cloud.succeed(f"{helper} list")) == []

# nothing on the box is plain: the marker is nowhere in its store
box.fail("grep -r -a -l VM-PLAINTEXT-MARKER /var/lib/box")

# the member's key opens it, whole, with the hold's signature on the summary
box.copy_from_machine(f"/var/lib/box/store/o/{nix['space']}/mail/{name}")
cloud.copy_from_host(str(box.out_dir / name), "/tmp/kept")
size = int(cloud.succeed("stat -c %s /tmp/msg.eml"))
opened = json.loads(cloud.succeed(f"{helper} open /tmp/kept"))
assert opened["marker"] and opened["length"] == size, (opened, size)
assert opened["proof"] == 1 and opened["summary"]["subject"] == "Your order", opened
assert opened["summary"]["checks"]["dkim"] == "unverified", opened
