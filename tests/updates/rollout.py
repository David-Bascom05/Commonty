# The box takes releases in waves through the alerts service's own code. Beside
# it are boxes that are not machines here, whose reports the test makes, signed
# with their keys: "first", which takes each release and stays healthy;
# "offline", which never reports; and "broken", which keeps the old release and
# then falls back from a new one.
import time

ALERTS = "http://127.0.0.1:8001"
OTHERS = ["first", "offline", "broken"]
# the wave's day (tests/updates/releases.nix)
WAVE = 40
worker.wait_for_unit("alerts.service")
worker.wait_for_open_port(8001)


def mail():
    return worker.succeed("cat /tmp/mailbox 2>/dev/null || true")


def report():
    """the box says how it is; a report is stamped to the second"""
    box.succeed("sleep 1.1")
    box.wait_until_succeeds("systemctl start commonty-enrol.service", timeout=120)
    box.succeed("systemctl start commonty-report.service")


def other(name, kept, trial=None, booted=True, failed=None):
    """a report from one of the others, keeping release `kept`"""
    checks = [
        {"name": "disks", "ok": True, "detail": ""},
        {"name": "release", "ok": True, "detail": "", "kept": kept, "trial": trial,
         "booted": booted, "bootId": "00000000-0000-0000-0000-000000000001", "failed": failed},
    ]
    text = json.dumps(checks, separators=(",", ":"))
    worker.succeed(
        "sleep 1.1",
        f"cd /tmp/af && printf '%s' {shlex.quote(text)} > report "
        "&& at=$(date +%s) "
        f"&& printf 'commonty report v1\\0{name}\\0%s\\0%s' $at $(sha256sum < report | cut -d' ' -f1) > message "
        f"&& sig=$(openssl dgst -sha256 -sign {name}.pem message | base64 -w0 | tr '+/' '-_' | tr -d '=') "
        "&& jq -cn --arg sig $sig --argjson at $at --rawfile report report "
        f"'{{box: \"{name}\", at: $at, sig: $sig, report: $report}}' "
        f"| curl -sf -H 'content-type: application/json' --data-binary @- {ALERTS}/api/report",
    )


def first(kept, trial=None, booted=True):
    other("first", kept, trial, booted)


def first_wave(names):
    """the admin signs the published release again, with this first wave"""
    worker.succeed(
        f"jq -c --argjson o {shlex.quote(json.dumps(names))} '.order = $o' /srv/release/release.json > /tmp/r.json",
        "ssh-keygen -q -Y sign -n commonty-release -f /tmp/admin-key /tmp/r.json",
        "mv /tmp/r.json /srv/release/release.json && mv /tmp/r.json.sig /srv/release/release.json.sig",
    )


def with_first(build):
    """the release has a system for the others too"""
    for name in OTHERS:
        build["boxes"][name] = dict(build["boxes"]["box"])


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


with subtest("the alerts service watches the box and the others"):
    worker.succeed(
        f"install -m 600 {nix['adminKey']} /tmp/admin-key",
        "mkdir -p /tmp/af/fleet/boxes",
        f"echo '{{\"alertsUrl\": \"{ALERTS}\", \"adminKeys\": []}}' > /tmp/af/fleet/fleet.json",
    )
    for name in OTHERS:
        worker.succeed(
            f"cd /tmp/af && openssl ecparam -name prime256v1 -genkey -noout -out {name}.pem "
            f"&& openssl pkey -in {name}.pem -pubout -outform DER | base64 -w0 > fleet/boxes/{name}.key"
        )
    key = laptop.succeed("cat /tmp/fleet/fleet/boxes/box.key").strip()
    worker.succeed(f"echo {shlex.quote(key)} > /tmp/af/fleet/boxes/box.key")
    worker.succeed("sleep 1.1", "commonty alerts publish --repo /tmp/af --key /tmp/admin-key")
    report()
    first(None)
    other("broken", None)

with subtest("the box, in the tenth, waits a day for the first wave; offline and not updated boxes hold nobody"):
    n = publish("good", whole=with_first)
    signed = json.loads(laptop.succeed("cat /tmp/release/release.json"))
    assert signed["order"] == sorted(["box", *OTHERS]), signed
    # the first wave is the others; the box is the only other box: the tenth
    first_wave(OTHERS)
    began = time.time()
    assert update() == 0
    said(f"release {n} waits: the tenth starts once the first wave has had a day on it")
    assert running() == installed
    # told when, it does not ask again before then
    assert update() == 0
    said("(asking again in 1 minutes)")
    # first takes it and stays healthy; broken keeps the old one; offline is never heard
    first(None, trial=n)
    first(n)
    other("broken", None)
    while time.time() < began + WAVE + 20:
        time.sleep(10)
        first(n)
        other("broken", None)
    assert update() == 0
    assert running() == RELEASES["good"], running()
    assert state()["counter"] == n, state()
    assert "rollout of" not in mail(), mail()

with subtest("a box that falls back pauses the rollout everywhere, and only that"):
    n = publish("flat", whole=with_first)
    first_wave(OTHERS)
    first(n - 1, trial=n)
    other("broken", n - 1, trial=n)
    other("broken", n - 1, failed=n)
    # its first question begins the rollout, and finds broken's fallback
    assert update() == 0
    said(f"release {n} waits: stopped at broken: it rolled it back; entire rollout paused")
    worker.wait_until_succeeds(f"grep -q 'the rollout of 0.{n} stopped at broken' /tmp/mailbox")
    assert "stopped at offline" not in mail(), mail()
    assert running() == RELEASES["good"]
    # resumed by an admin: the waves go on once first has been healthy a day on it
    worker.succeed("sleep 1.1", f"commonty alerts resume-rollout --counter {n} --repo /tmp/af --key /tmp/admin-key")
    first(n)
    deadline = time.time() + WAVE + 180
    while running() != RELEASES["flat"] and time.time() < deadline:
        time.sleep(10)
        first(n)
        assert update() == 0
    assert running() == RELEASES["flat"], running()

with subtest("an urgent release goes to every box at once"):
    n = publish("good", whole=with_first, flags="--urgent")
    first_wave(OTHERS)
    assert update() == 0
    assert running() == RELEASES["good"], running()
    assert state()["counter"] == n

with subtest("a release switched to is not healthy until the box has booted it"):
    # taken by an agent that does not prove booting; the next is not
    publish("boot-proof", whole=with_first, flags="--urgent")
    assert update() == 0 and running() == RELEASES["boot-proof"]
    n = publish("boot-proof-2", whole=with_first, flags="--urgent")
    assert update() == 0 and running() == RELEASES["boot-proof-2"]
    assert state()["unbooted"]["trial"]["counter"] == n, state()
    report()
    # a box in the wave after it would wait for it
    assert not may(n, ["box"])["go"]
    # the next look restarts into it, and the boot proves it
    restart_into_release()
    settled()
    said(f"release {n} has booted and is healthy")
    assert running() == RELEASES["boot-proof-2"]
    assert state()["unbooted"] is None and state()["counter"] == n, state()
    report()
    # healthy from the first report whose checks all pass, which after a
    # restart can be a report or two later; then the wave's day (WAVE)
    deadline = time.time() + 240
    while True:
        time.sleep(15)
        report()
        answer = may(n, ["box"])
        if answer == {"go": True, "why": ""} or time.time() > deadline:
            break
    assert answer == {"go": True, "why": ""}, answer
    # unsigned, the same question changes nothing and is refused
    unsigned = json.dumps({"box": "first", "counter": n + 50, "before": []})
    worker.fail(
        f"curl -sf -H 'content-type: application/json' --data {shlex.quote(unsigned)} {ALERTS}/api/rollout"
    )
