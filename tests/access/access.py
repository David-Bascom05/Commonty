start_all()
box.wait_for_unit("sshd.service")
box.wait_for_open_port(22)
box.wait_for_open_port(8080)
laptop.wait_for_unit("multi-user.target")

SSH = "ssh -o BatchMode=yes -o StrictHostKeyChecking=no -o ConnectTimeout=10"

with subtest("the admin's key logs in, and has root"):
    laptop.wait_until_succeeds(f"{SSH} -i /etc/admin-key admin@box true", timeout=60)
    assert laptop.succeed(f"{SSH} -i /etc/admin-key admin@box sudo id -u").strip() == "0"

with subtest("no one else gets in"):
    laptop.fail(f"{SSH} -i /etc/admin-key root@box true")
    laptop.succeed("ssh-keygen -q -t ed25519 -N '' -f /tmp/stranger")
    laptop.fail(f"{SSH} -i /tmp/stranger admin@box true")
    offered = laptop.fail(
        f"{SSH} -o PubkeyAuthentication=no -o PreferredAuthentications=password admin@box true 2>&1"
    )
    assert "Permission denied (publickey)" in offered, offered

with subtest("a key a user adds in their home is not read"):
    pub = laptop.succeed("cat /tmp/stranger.pub").strip()
    box.succeed(
        "install -d -o admin -g users -m 700 /home/admin/.ssh",
        f"echo '{pub}' > /home/admin/.ssh/authorized_keys",
        "chown admin:users /home/admin/.ssh/authorized_keys",
    )
    laptop.fail(f"{SSH} -i /tmp/stranger admin@box true")

with subtest("only declared ports answer"):
    box.succeed("curl -sf http://127.0.0.1:8080 >/dev/null")
    laptop.fail("curl -sf --max-time 5 http://box:8080")

with subtest("the screen shows the key to compare"):
    box.wait_for_unit("multi-user.target")
    shown = box.succeed("ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub").split()[1]
    box.wait_until_succeeds("test -s /run/commonty-screen.issue", timeout=60)
    screen = box.succeed("agetty --show-issue")
    assert shown in screen, screen
    # one of its addresses, whichever the screen picks
    lines = box.succeed("ip -4 -o addr show scope global").splitlines()
    addresses = [line.split()[3].split("/")[0] for line in lines]
    assert any(f"address {a}\n" in screen for a in addresses), screen

with subtest("swap is in memory only"):
    swaps = box.succeed("swapon --show=NAME --noheadings").split()
    assert swaps == ["/dev/zram0"], swaps
