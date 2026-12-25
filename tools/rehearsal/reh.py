#!/usr/bin/env python3
"""The coming release rehearsed in its order, on one machine, made-up data.
Run a stage at a time: reh.py setup | state | dev NAME OP k=v... | ..."""
import base64, json, os, pathlib, signal, subprocess, sys, time

R = pathlib.Path(__file__).resolve().parent
W = pathlib.Path("/dev/shm/reh")
TREE = {"old": R / "old", "new": R / "new"}
BIN = {"old": R / "t-old/debug", "new": R / "t-new/debug"}
def _app(v):
    found = [p for p in (R / f"t-{v}/debug/deps").glob("commonty_app-*") if p.suffix == "" and os.access(p, os.X_OK)]
    return max(found, key=lambda p: p.stat().st_mtime) if found else None


APP = {v: _app(v) for v in ("old", "new")}
STATE = W / "state.json"
PORT = {"mail": 7002, "storage": 7003}
MAIL_SEED = bytes([93] * 32).hex()
CLOCK = {"LD_PRELOAD": "/usr/lib/x86_64-linux-gnu/faketime/libfaketime.so.1", "FAKETIME_TIMESTAMP_FILE": str(W / "faketime"),
         "FAKETIME_NO_CACHE": "0", "FAKETIME_DONT_FAKE_MONOTONIC": "1"}


def load():
    return json.loads(STATE.read_text()) if STATE.exists() else {"pids": {}, "boxes": {}, "app": {}}


def save(s):
    STATE.write_text(json.dumps(s, indent=1))


def pub(seed_hex):
    der = bytes.fromhex("302e020100300506032b657004220420" + seed_hex)
    out = subprocess.run(["openssl", "pkey", "-inform", "DER", "-pubout", "-outform", "DER"], input=der, capture_output=True, check=True).stdout
    return out[-32:].hex()


def spawn(s, name, args, env=None):
    log = open(W / f"{name}.log", "a")
    p = subprocess.Popen([str(a) for a in args], stdout=log, stderr=subprocess.STDOUT, env={**os.environ, **CLOCK, **(env or {})}, start_new_session=True)
    s["pids"][name] = p.pid


def stop(s, name, sig=signal.SIGTERM):
    pid = s["pids"].pop(name, None)
    if pid:
        try:
            os.killpg(pid, sig)
        except ProcessLookupError:
            return
        for _ in range(100):
            try:
                if os.waitpid(pid, os.WNOHANG)[0]:
                    return
            except ChildProcessError:
                if not pathlib.Path(f"/proc/{pid}").exists() or "State:\tZ" in pathlib.Path(f"/proc/{pid}/status").read_text():
                    return
            time.sleep(0.05)


def wait_port(port):
    import socket
    for _ in range(200):
        try:
            socket.create_connection(("127.0.0.1", port), 0.2).close()
            return
        except OSError:
            time.sleep(0.05)
    raise SystemExit(f"nothing listens on {port}")


def users(s):
    spawn(s, "users", [BIN["old"] / "examples/reh_users", W / "admin.pub"])
    wait_port(7001)


def mail(s, version="old"):
    spawn(s, "mail", ["node", TREE[version] / "workers/mail/serve.mjs"], {
        "DOMAIN": "commonty.org", "NAMES_KEY": pub(bytes([91] * 32).hex()), "USERS_ORIGIN": "http://127.0.0.1:7001",
        "USERS_KEY": pub(bytes([92] * 32).hex()), "WORKER_SEED": MAIL_SEED, "WORKER_KEY": pub(MAIL_SEED),
        "NOTICE_FROM": "notices@commonty.org", "LINK_ORIGIN": "https://commonty.org", "CF_ACCOUNT": "acct",
        "CF_API_TOKEN": "token", "PORT": str(PORT["mail"]), "NOTICES": str(W / "notices"), "TEST_EMAIL": "1", "FAKE_CF": "1", "ROWS": str(W / "mail-rows")})
    wait_port(PORT["mail"])


def storage(s, version, limits):
    tpm = {b: {"tpm": v["tpm"]} for b, v in s["boxes"].items()}
    env = {"OWNER": s["root"]["owner"], "OWNERS": s["root"]["ann"], "BOXES": json.dumps(tpm),
           "WORKER_SEED": "07" * 32, "WORKER_KEY": pub("07" * 32), "FROM": "storage@commonty.org", "TO": "admin@example.net",
           "PORT": str(PORT["storage"]), "MAILBOX": str(W / "admin-mail"), "USERS_URL": "http://127.0.0.1:7001",
           "NAMES_KEY": pub(bytes([91] * 32).hex()), "ROWS": str(W / "rows")}
    if not limits:
        env["RELAY_SCALE"] = "1000000"
    spawn(s, "storage", ["node", TREE[version] / "workers/storage/serve.mjs"], env)
    wait_port(PORT["storage"])
    s["storage"] = {"version": version, "limits": limits}


def box(s, name, version):
    b = s["boxes"][name]
    stop(s, name, signal.SIGKILL)
    began = (W / f"{name}.log").stat().st_size if (W / f"{name}.log").exists() else 0
    spawn(s, name, [BIN[version] / "commonty-storage-box", "--config", b["config"], "serve"])
    for _ in range(400):
        if "serving " in (W / f"{name}.log").read_text()[began:]:
            break
        time.sleep(0.05)
    else:
        raise SystemExit(f"{name} did not serve: {(W / f'{name}.log').read_text()[began:][-800:]}")
    b["version"] = version
    time.sleep(1.1)


def mailbox(s, version):
    stop(s, "mailbox")
    spawn(s, "mailbox", [BIN[version] / "commonty-mail-box", "--config", W / "mailbox.json", "serve"])


def world(s):
    w = {"admin": (W / "admin.pub").read_text().strip(), "mail_url": f"http://127.0.0.1:{PORT['mail']}"}
    if s.get("root"):
        w["storage_url"] = f"http://127.0.0.1:{PORT['storage']}"
        w["storage_key"] = pub("07" * 32)
        w["boxes"] = [{"place": b["place"], "name": n, "spec": b["spec"], "relay": b["relay"]} for n, b in s["boxes"].items()]
    (W / "world.json").write_text(json.dumps(w))


def dev(s, who, op, **args):
    """one command on one device, as its app version does it"""
    version = s["app"].get(who, "old")
    if who == "away" or who.startswith("away-"):
        args["route"] = "relay"
    cmd = {"world": str(W / "world.json"), "dir": str(W / "devices" / who), "op": op, **args}
    exe = APP[version]
    try:
        # away from home: this group cannot open a connection to a box (iptables)
        away = ["setpriv", "--regid", "4242", "--clear-groups"] if "route" in args else []
        out = subprocess.run([*away, str(exe), "--exact", "reh::reh", "--nocapture"], env={**os.environ, **CLOCK, "REH": json.dumps(cmd), "HOME": str(W / "homes" / who)}, capture_output=True, text=True, timeout=int(os.environ.get("REH_WAIT", "180")))
    except subprocess.TimeoutExpired:
        return {"ok": False, "out": "no answer in 180 s", "ms": 180000}
    for line in out.stdout.splitlines():
        if "REH {" in line:
            r = json.loads(line[line.index("REH {") + 4:])
            r["said"] = [l for l in out.stderr.splitlines() if l.strip()][-4000:]
            return r
    return {"ok": False, "out": "the app stopped: " + (out.stdout + out.stderr)[-1500:], "ms": 0}


def must(r, what):
    if not r["ok"]:
        raise SystemExit(f"{what}: {r['out']}\n" + "\n".join(r.get("said", [])))
    return r["out"]


def openssl(*a, data=None):
    return subprocess.run(["openssl", *a], input=data, capture_output=True, check=True).stdout


def setup():
    for name in list(load().get("pids", {})):
        s = load()
        stop(s, name, signal.SIGKILL)
        save(s)
    subprocess.run(["rm", "-rf", str(W)])
    (W / "devices").mkdir(parents=True)
    (W / "fleet").mkdir()
    (W / "faketime").write_text("+0")
    s = load()
    subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "admin", "-f", str(W / "admin")], check=True)
    admin = (W / "admin.pub").read_text().strip()
    (W / "fleet/fleet.json").write_text(json.dumps({"adminKeys": [admin]}))
    mail(s)
    users(s)
    STATE.write_text("{}")
    out = subprocess.run([str(BIN["old"] / "commonty"), "account", "first-invite", "--owner", "05" * 32, "--repo", str(W), "--url", "http://127.0.0.1:7001", "--key", str(W / "admin")], capture_output=True, text=True, check=True).stdout
    invite = next(l for l in out.splitlines() if l.startswith("Invite code: ")).split(": ", 1)[1]
    world(s)
    s["root"] = {}
    owner = must(dev(s, "laptop", "signup", name="owner", invite=invite), "owner signs up")["root"]
    invite = must(dev(s, "laptop", "invite"), "owner invites")["invite"]
    ann = must(dev(s, "ann", "signup", name="ann", invite=invite), "ann signs up")["root"]
    s["root"] = {"owner": owner, "ann": ann}
    for i, name in enumerate(("box1", "box2", "box3")):
        d = W / name
        d.mkdir()
        cfg = {"listen": f"127.0.0.1:{7101 + i}", "data": str(d / "data"), "key_file": str(d / "key"), "name": name,
               "home": f"home{i}", "region": "here", "owners": [owner, ann], "transport": False, "repair_every": 60,
               "worker": "http://127.0.0.1:7003", "worker_key": pub("07" * 32), "relay": "http://127.0.0.1:7003",
               "users": "http://127.0.0.1:7001", "users_owner": "05" * 32, "users_names_key": pub(bytes([91] * 32).hex()), "admin_keys": [admin]}
        (d / "box.json").write_text(json.dumps(cfg))
        key = subprocess.run([str(BIN["old"] / "commonty-storage-box"), "--config", str(d / "box.json"), "key"], capture_output=True, text=True, check=True).stdout.strip()
        tpm, at = d / "tpm.pem", int(time.time())
        openssl("ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", str(tpm))
        b64 = lambda raw: base64.urlsafe_b64encode(raw).decode().rstrip("=")
        pk = b64(openssl("ec", "-in", str(tpm), "-pubout", "-outform", "DER"))
        signed = openssl("dgst", "-sha256", "-sign", str(tpm), data=f"commonty storage key v2\0{name}\0{key}\0{at}".encode())
        (d / "key.tpm").write_text(f"{at} {b64(signed)}\n")
        s["boxes"][name] = {"config": str(d / "box.json"), "key": key, "tpm": pk,
                            "spec": f"net:{key}?direct=http://127.0.0.1:{7101 + i}&relay=http://127.0.0.1:7003&tpm={pk}",
                            "relay": f"net:{key}?direct=http://127.0.0.1:{7101 + i}&relay=http://127.0.0.1:7003&tpm={pk}"}
    for name, b in s["boxes"].items():
        cfg = json.loads(pathlib.Path(b["config"]).read_text())
        cfg["peers"] = [{"key": o["key"], "name": n, "home": f"home{n[-1]}", "region": "here",
                         "addrs": [f"http://127.0.0.1:{7100 + int(n[-1])}"]} for n, o in s["boxes"].items() if n != name]
        pathlib.Path(b["config"]).write_text(json.dumps(cfg))
    storage(s, "old", limits=False)
    for name, b in s["boxes"].items():
        b["place"] = int(must(dev(s, "laptop", "place", key=b["key"]), "place"))
        box(s, name, "old")
    account = {n: json.loads((W / "devices" / d / "account.json").read_text())["account"] for n, d in (("owner", "laptop"), ("ann", "ann"))}
    (W / "mail-accounts").write_text("".join(f"{account[n]} {s['root'][n]}\n" for n in account))
    (W / "mailbox.json").write_text(json.dumps({"worker": f"http://127.0.0.1:{PORT['mail']}", "data": str(W / "box1/data"), "key_file": str(W / "box1/key"), "accounts_file": str(W / "mail-accounts"), "every": 2}))
    mailbox(s, "old")
    world(s)
    for who in ("laptop", "ann"):
        must(dev(s, who, "sync"), f"{who} syncs")
    code = must(dev(s, "desktop", "join", name="owner"), "the desktop asks to join")["code"]
    must(dev(s, "laptop", "approve", code=code), "the laptop approves")
    assert must(dev(s, "desktop", "poll"), "the desktop polls")["done"]
    code = must(dev(s, "away", "join", name="owner"), "the away device asks to join")["code"]
    must(dev(s, "laptop", "approve", code=code), "the laptop approves")
    save(s)
    must(dev(s, "laptop", "sync"), "the laptop syncs")
    assert must(dev(s, "away", "poll"), "the away device polls")["done"]
    # a space shared with the second account
    oid = must(dev(s, "laptop", "org", org={"do": "found", "name": "home", "kind": "work"}), "found")["id"]
    must(dev(s, "laptop", "org", org={"do": "add", "id": oid, "username": "ann", "rung": "write", "at": {"service": "files"}, "pin": "654321"}), "add ann")
    s["org"] = oid
    save(s)


if __name__ == "__main__":
    what, *rest = sys.argv[1:]
    if what == "setup":
        setup()
    elif what == "dev":
        s = load()
        s.setdefault("app", {})
        print(json.dumps(dev(s, rest[0], rest[1], **dict(a.split("=", 1) for a in rest[2:])), indent=1))
