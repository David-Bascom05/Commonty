start_all()
for machine in [first, second]:
    machine.wait_for_unit("commonty-secrets-key.service")
admin.wait_for_unit("multi-user.target")

recipient = first.succeed("cat /var/lib/commonty/secrets-key.pub").strip()
with subtest("each box makes a key of its own in its TPM"):
    # a recipient only a TPM's holder can open for: tagged, in current versions
    assert recipient.startswith(("age1tag1", "age1tpm1")), recipient
    assert recipient != second.succeed("cat /var/lib/commonty/secrets-key.pub").strip()

# the admin encrypts a keyboard password to the first box and to their own key
admin.succeed("age-keygen -o /tmp/editor 2>/dev/null")
editor = admin.succeed("age-keygen -y /tmp/editor").strip()
hashed = admin.succeed("mkpasswd -m yescrypt correct-horse").strip()
admin.succeed(
    f"printf 'console-password-hash: %s\\ntunnel-token: a-tunnel-token\\n' '{hashed}' > /tmp/plain.yaml",
    f"sops --encrypt --age '{recipient},{editor}' /tmp/plain.yaml > /tmp/secrets.yaml",
)
admin.fail(f"grep -F '{hashed}' /tmp/secrets.yaml")
sealed = admin.succeed("base64 -w0 /tmp/secrets.yaml")


def deliver(machine):
    machine.succeed(
        "mkdir -p /var/lib/test",
        f"echo {sealed} | base64 -d > /var/lib/test/secrets.yaml",
    )


def password(machine):
    return machine.succeed("getent shadow admin | cut -d: -f2").strip()


with subtest("the box it is for opens it, and takes the keyboard password"):
    deliver(first)
    first.succeed("/run/current-system/activate")
    assert password(first) == hashed, password(first)

with subtest("the tunnel is given its token, and nothing else can read it"):
    first.succeed("systemctl restart commonty-tunnel.service")
    first.wait_until_succeeds("journalctl -u commonty-tunnel -o cat | grep -qx 'given: a-tunnel-token'")
    first.succeed("test $(stat -c %a /run/secrets/tunnel-token) = 400")

with subtest("the password is only for the keyboard"):
    first.succeed("grep -x 'PasswordAuthentication no' /etc/ssh/sshd_config")

with subtest("another box cannot open it"):
    deliver(second)
    second.fail("/run/current-system/activate")
    assert password(second) != hashed

with subtest("the admin can"):
    out = admin.succeed("SOPS_AGE_KEY_FILE=/tmp/editor sops --decrypt /tmp/secrets.yaml")
    assert hashed in out

with subtest("the key survives a restart, and stays the same"):
    first.shutdown()
    first.start()
    first.wait_for_unit("multi-user.target")
    assert first.succeed("cat /var/lib/commonty/secrets-key.pub").strip() == recipient
