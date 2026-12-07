# The box is second in each release's order. Ahead of it is "first", a box
# that is not a machine here: the test makes its reports, signed with its key
import time

ALERTS = "http://127.0.0.1:8001"
worker.wait_for_unit("alerts.service")
worker.wait_for_open_port(8001)


def mail():
    return worker.succeed("cat /tmp/mailbox 2>/dev/null || true")


def report():
    """the box says how it is; a report is stamped to the second"""
    box.succeed("sleep 1.1")
    box.wait_until_succeeds("systemctl start commonty-enrol.service", timeout=120)
    box.succeed("systemctl start commonty-report.service")


def first(kept, trial=None, booted=True):
    """a report from first, keeping release `kept`"""
    checks = [
        {"name": "disks", "ok": True, "detail": ""},
        {"name": "release", "ok": True, "detail": "", "kept": kept, "trial": trial,
         "booted": booted, "bootId": "00000000-0000-0000-0000-000000000001", "failed": None},
    ]
    text = json.dumps(checks, separators=(",", ":"))
    worker.succeed(
        "sleep 1.1",
        f"cd /tmp/af && printf '%s' {shlex.quote(text)} > report "
        "&& at=$(date +%s) "
        "&& printf 'commonty report v1\\0first\\0%s\\0%s' $at $(sha256sum < report | cut -d' ' -f1) > message "
        "&& sig=$(openssl dgst -sha256 -sign first.pem message | base64 -w0 | tr '+/' '-_' | tr -d '=') "
        "&& jq -cn --arg sig $sig --argjson at $at --rawfile report report "
        "'{box: \"first\", at: $at, sig: $sig, report: $report}' "
        f"| curl -sf -H 'content-type: application/json' --data-binary @- {ALERTS}/api/report",
    )


def with_first(build):
    """the release has a system for first too, which goes before the box"""
    build["boxes"]["first"] = dict(build["boxes"]["box"])


def may(counter, order):
    """what the service tells first, asking about a release the admin signed
    with this order, the question signed with first's key"""
    release = json.dumps({"counter": counter, "rev": "r", "created": 1, "boxes": {}, "order": order})
    laptop.succeed(
        f"printf '%s' {shlex.quote(release)} > /tmp/asked.json",
        "rm -f /tmp/asked.json.sig && ssh-keygen -q -Y sign -n commonty-release -f /etc/admin-key /tmp/asked.json",
    )
    for name in ["asked.json", "asked.json.sig"]:
        data = laptop.succeed(f"base64 -w0 /tmp/{name}")
        worker.succeed(f"echo {data} | base64 -d > /tmp/af/{name}")
    return json.loads(
        worker.succeed(
            "sleep 1.1",
            "cd /tmp/af && jq -cn --rawfile release asked.json --rawfile releaseSig asked.json.sig "
            "'{release: $release, releaseSig: $releaseSig}' | tr -d '\\n' > question "
            "&& at=$(date +%s) "
            "&& printf 'commonty rollout v1\\0first\\0%s\\0%s' $at $(sha256sum < question | cut -d' ' -f1) > message "
            "&& sig=$(openssl dgst -sha256 -sign first.pem message | base64 -w0 | tr '+/' '-_' | tr -d '=') "
            "&& jq -cn --arg sig $sig --argjson at $at --rawfile question question "
            "'{box: \"first\", at: $at, sig: $sig, question: $question}' "
            f"| curl -sf -H 'content-type: application/json' --data-binary @- {ALERTS}/api/rollout",
        )
    )


with subtest("the alerts service watches the box and first"):
    worker.succeed(
        f"install -m 600 {nix['adminKey']} /tmp/admin-key",
        "mkdir -p /tmp/af/fleet/boxes",
        f"echo '{{\"alertsUrl\": \"{ALERTS}\", \"adminKeys\": []}}' > /tmp/af/fleet/fleet.json",
        "cd /tmp/af && openssl ecparam -name prime256v1 -genkey -noout -out first.pem "
        "&& openssl pkey -in first.pem -pubout -outform DER | base64 -w0 > fleet/boxes/first.key",
    )
    key = laptop.succeed("cat /tmp/fleet/fleet/boxes/box.key").strip()
    worker.succeed(f"echo {shlex.quote(key)} > /tmp/af/fleet/boxes/box.key")
    worker.succeed("sleep 1.1", "commonty alerts publish --repo /tmp/af --key /tmp/admin-key")
    # first is the least important box: it goes first
    laptop.succeed("echo '{\"importance\": -1}' > /tmp/fleet/fleet/boxes/first.json")
    report()
    first(None)

with subtest("the box waits until first has been healthy on the release a while"):
    n = publish("good", whole=with_first)
    signed = json.loads(laptop.succeed("cat /tmp/release/release.json"))
    assert signed["order"] == ["first", "box"], signed
    assert update() == 0
    said(f"release {n} waits: waiting for first")
    assert running() == installed
    first(n, trial=n)
    assert update() == 0 and running() == installed
    first(n)
    assert update() == 0
    said(f"release {n} waits: waiting for first to stay healthy a while")
    for _ in range(3):
        time.sleep(15)
        first(n)
    assert update() == 0
    assert running() == RELEASES["good"], running()
    assert state()["counter"] == n, state()

with subtest("first starts a release and goes silent: the box waits, and it is mailed"):
    n = publish("flat", whole=with_first)
    first(n - 1, trial=n)
    time.sleep(50)
    assert update() == 0
    said(f"release {n} waits: stopped at first: it went silent during the rollout")
    assert running() == RELEASES["good"]
    worker.wait_until_succeeds(f"grep -q 'the rollout of 0.{n} stopped at first' /tmp/mailbox")

with subtest("an urgent release goes to every box at once"):
    n = publish("flat", whole=with_first, flags="--urgent")
    assert update() == 0
    assert running() == RELEASES["flat"], running()
    assert state()["counter"] == n

with subtest("first, silent since before a rollout began, is skipped"):
    n = publish("good", whole=with_first)
    assert update() == 0
    said("skipped, offline before it began: first")
    assert running() == RELEASES["good"], running()

with subtest("a release switched to is not healthy until the box has booted it"):
    # taken by an agent that does not prove booting; the next is not
    publish("boot-proof", whole=with_first, flags="--urgent")
    assert update() == 0 and running() == RELEASES["boot-proof"]
    n = publish("boot-proof-2", whole=with_first, flags="--urgent")
    assert update() == 0 and running() == RELEASES["boot-proof-2"]
    assert state()["unbooted"]["trial"]["counter"] == n, state()
    report()
    # a box after it in the order would wait for it
    assert not may(n, ["box", "first"])["go"]
    # the next look restarts into it, and the boot proves it
    restart_into_release()
    settled()
    said(f"release {n} has booted and is healthy")
    assert running() == RELEASES["boot-proof-2"]
    assert state()["unbooted"] is None and state()["counter"] == n, state()
    report()
    # healthy from the first report whose checks all pass, which after a
    # restart can be a report or two later; then the settle time (SETTLE)
    deadline = time.time() + 240
    while True:
        time.sleep(15)
        report()
        answer = may(n, ["box", "first"])
        if answer == {"go": True, "why": ""} or time.time() > deadline:
            break
    assert answer == {"go": True, "why": ""}, answer
    # unsigned, the same question changes nothing and is refused
    unsigned = json.dumps({"box": "first", "counter": n + 50, "before": []})
    worker.fail(
        f"curl -sf -H 'content-type: application/json' --data {shlex.quote(unsigned)} {ALERTS}/api/rollout"
    )
