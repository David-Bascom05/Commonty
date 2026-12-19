# One command from a machine booted from a stick to a box that has restarted by
# itself: nobody reads an address or a fingerprint off it
worker.start()
worker.wait_for_unit("unlock.service")
worker.wait_for_unit("dnsmasq.service")
ready(laptop, installer)
installer.wait_for_unit("commonty-proof.service")
laptop.succeed(
    "mkdir -p /root/.config/commonty/tickets",
    f"echo {nix['ticket']} > /root/.config/commonty/tickets/test.ticket",
    "cd /tmp/fleet && git init -q && git config user.name test "
    "&& git config user.email test@invalid",
)

with subtest("the command finds the installer by itself, installs and restarts it"):
    laptop.succeed(
        "(cd /tmp && commonty install --name box -i /etc/admin-key --repo /tmp/fleet "
        f"--url http://192.168.1.250:8000 --system-disk {SYSTEM} --data-disk {DATA} "
        f"--test-machine --yes --store-paths {nix['disko']} {nix['toplevel']} "
        "> /tmp/install.log 2>&1; echo $? > /tmp/install.done) >&2 &"
    )
    installer.wait_for_shutdown()

# it only ever logs into the box by the key it committed: succeeding shows that
# key is the box's
with subtest("it then enrols the box, restarts it, proves it and commits"):
    carry(installer, box)
    box.start(allow_reboot=True)
    import time as _t
    for _i in range(70):
        if laptop.execute("test -s /tmp/install.done")[0] == 0: break
        print("INSTALLLOG", _i, laptop.execute("tail -c 200 /tmp/install.log")[1].replace("\n", " | "))
        print("LAPTOPPS", _i, laptop.execute("ps -eo pid,etimes,args | grep -E '[s]sh |[c]ommonty' | cut -c1-160; ss -tnp | grep ':22 ' | head -5")[1].replace("\n", " | "))
        _t.sleep(10)
    laptop.wait_until_succeeds("test -s /tmp/install.done", timeout=60)
    said = laptop.succeed("cat /tmp/install.log")
    assert laptop.succeed("cat /tmp/install.done").strip() == "0", said
    assert "found it at" in said and "restarted and opened by itself" in said, said
    kept = laptop.succeed("git -C /tmp/fleet ls-files").split()
    for name in ["box.json", "box.key", "box.recipient", "box.hostkey"]:
        assert f"fleet/boxes/{name}" in kept, kept
    assert "fleet/recovery/box.age" in kept, kept
    facts = laptop.succeed("git -C /tmp/fleet show HEAD:fleet/boxes/box.json")
    assert "by-id" not in facts and "/dev/disk/by-partuuid/" in facts, facts
