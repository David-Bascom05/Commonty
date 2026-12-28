#!/usr/bin/env python3
"""Deploy and check the Workers fleet/workers.json declares
(docs/internal/releases.md, The release train).

Every setting and binding comes from the repository: the declaration, and the
fleet.json fields it names. Only what must never be in a public repository is
kept as Cloudflare has it, and the declaration says which (`keep`): a send_email
binding's address, the controller's DEPLOYMENT pins. Secrets are kept by name
and never read. A deploy sends the whole binding list, so it cannot drop one; a
check after it fails on a binding missing, changed or not declared, on Workers
Logs or Logpush on, and on a health check that does not answer.

  workers.py plan     [--only NAME] [--no-build]
  workers.py deploy   [--only NAME] [--rev REV] [--dry-run] [--no-build]
  workers.py verify   [--only NAME] [--no-build]

The token is CLOUDFLARE_API_TOKEN, else --token-file. It goes into a request
header only, never onto a command line or into the output.
"""
import argparse
import hashlib
import http.client
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request
import uuid

API = "https://api.cloudflare.com/client/v4"
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
# set on every Worker by each deploy: "<commit> <digest of what was sent>"
DEPLOYED = "DEPLOYED"
HEALTH_WAIT = 120
UPLOADS = 3


class Refused(Exception):
    pass


def load(repo):
    with open(os.path.join(repo, "fleet/workers.json")) as f:
        declared = json.load(f)
    with open(os.path.join(repo, "fleet/fleet.json")) as f:
        fleet = json.load(f)
    # CI's release keys reach no Worker that cannot check build provenance:
    # people's keys apart from CI's (docs/design/repository-ci.md)
    ci = [" ".join(k.split()[:2]) for k in (fleet.get("releaseProvenance") or {}).get("keys", [])]
    fleet["releaseKeysPeople"] = [k for k in fleet.get("releaseKeys", []) if " ".join(k.split()[:2]) not in ci]
    fleet["releaseKeysCi"] = [k for k in fleet.get("releaseKeys", []) if " ".join(k.split()[:2]) in ci]
    return declared, fleet


def box_keys(repo):
    """BOXES: each box's TPM key (fleet/boxes/<name>.key), as the storage Worker reads them"""
    folder = os.path.join(repo, "fleet/boxes")
    out = {}
    for name in sorted(os.listdir(folder)):
        if name.endswith(".key"):
            with open(os.path.join(folder, name)) as f:
                out[name[: -len(".key")]] = {"tpm": f.read().strip()}
    return json.dumps(out, separators=(",", ":"))


def fleet_text(fleet, field, end=""):
    value = fleet.get(field)
    if value is None:
        raise Refused(f"fleet.json has no {field}")
    if isinstance(value, dict):
        return json.dumps(value, separators=(",", ":")) + end
    if isinstance(value, list):
        return "\n".join(value) + end
    return str(value) + end


def resolve(spec, fleet, repo, live):
    """One binding as it is sent, and the part of it the repository decides
    (the digest's input). `live` is the binding Cloudflare has now, if any"""
    out = {k: v for k, v in spec.items() if k in ("type", "name", "text", "class_name", "namespace_id", "service", "environment")}
    if "fleet" in spec:
        out["text"] = fleet_text(fleet, spec["fleet"], spec.get("end", ""))
    if "boxes" in spec:
        out["text"] = box_keys(repo)
    decided = dict(out)
    for field in spec.get("keep", []):
        if not live or not live.get(field):
            raise Refused(f"{spec['name']}: Cloudflare has no {field} to keep; set it once by hand")
        out[field] = live[field]
    if "json_fleet" in spec:
        doc = json.loads(out["text"])
        for key, field in spec["json_fleet"].items():
            doc[key] = fleet[field]
            decided[key] = fleet[field]
        # a pinned box once carried a name for its home: which boxes share
        # one is not Cloudflare's to hold (docs/design/addresses.md). Emptied
        # and not taken out: the controller before this one does not read a
        # pin without the field, and it must be possible to go back to it.
        # Take it out with Node::legacy_home (core/control/worker/scheduler.rs)
        for pin in doc.get("pins", []):
            if isinstance(pin, dict) and isinstance(pin.get("node"), dict) and "home" in pin["node"]:
                pin["node"]["home"] = ""
        out["text"] = json.dumps(doc)
    return out, decided


def modules(worker, repo, build):
    """[(name, bytes, content type)]: the files named, or a build's top-level .js and .wasm"""
    if "build" in worker:
        if not build:
            return None
        path = subprocess.run(
            ["nix", "build", f".#{worker['build']}", "--no-link", "--print-out-paths"],
            cwd=repo, check=True, capture_output=True, text=True,
        ).stdout.strip().splitlines()[-1]
        out = []
        for name in sorted(os.listdir(path)):
            kind = {"js": "application/javascript+module", "wasm": "application/wasm"}.get(name.rsplit(".", 1)[-1])
            if kind and os.path.isfile(os.path.join(path, name)):
                with open(os.path.join(path, name), "rb") as f:
                    out.append((name, f.read(), kind))
        if not any(n == worker["main_module"] for n, _, _ in out):
            raise Refused(f"{worker['build']} built no {worker['main_module']}")
        return out
    out = []
    for m in worker["modules"]:
        with open(os.path.join(repo, m["path"]), "rb") as f:
            out.append((m["name"], f.read(), "application/javascript+module"))
    return out


def digest(worker, files, decided):
    h = hashlib.sha256()
    for name, data, kind in files:
        h.update(f"{name}\0{kind}\0{len(data)}\0".encode())
        h.update(data)
    settings = {k: worker.get(k) for k in ("main_module", "compatibility_date", "secrets", "crons", "workers_dev")}
    h.update(json.dumps([settings, decided], sort_keys=True).encode())
    return h.hexdigest()[:32]


class Cloudflare:
    def __init__(self, account, token):
        self.account = account
        self._token = token

    def ask(self, method, path, body=None, content_type="application/json"):
        url = path if path.startswith("https://") else f"{API}/accounts/{self.account}/{path}"
        request = urllib.request.Request(url, data=body, method=method)
        request.add_header("Authorization", f"Bearer {self._token}")
        request.add_header("User-Agent", "commonty-release-train")
        if body is not None:
            request.add_header("Content-Type", content_type)
        try:
            with urllib.request.urlopen(request, timeout=300) as r:
                answer = json.load(r)
        except urllib.error.HTTPError as e:
            try:
                answer = json.load(e)
            except ValueError:
                raise Refused(f"{method} {path}: HTTP {e.code}") from None
        if not answer.get("success"):
            raise Refused(f"{method} {path}: Cloudflare refused: {answer.get('errors')}")
        return answer.get("result")

    def code(self, script):
        """The modules `script` runs, as one multipart body; refused unless whole"""
        request = urllib.request.Request(f"{API}/accounts/{self.account}/workers/scripts/{script}")
        request.add_header("Authorization", f"Bearer {self._token}")
        request.add_header("User-Agent", "commonty-release-train")
        try:
            with urllib.request.urlopen(request, timeout=60) as r:
                boundary, body = r.headers.get_param("boundary"), r.read()
        except http.client.HTTPException as e:
            raise Refused(f"{script}: its code was not read whole ({e})") from None
        if not boundary or not body.rstrip().endswith(f"--{boundary}--".encode()):
            raise Refused(f"{script}: its code was not read whole")
        return body

    def ask_graphql(self, text):
        request = urllib.request.Request(f"{API}/graphql", data=json.dumps({"query": text}).encode(), method="POST")
        request.add_header("Authorization", f"Bearer {self._token}")
        request.add_header("User-Agent", "commonty-release-train")
        request.add_header("Content-Type", "application/json")
        try:
            with urllib.request.urlopen(request, timeout=60) as r:
                answer = json.load(r)
        except (urllib.error.URLError, ValueError) as e:
            raise Refused(f"Cloudflare's usage could not be read ({e}): nothing deployed") from None
        if answer.get("errors") or not answer.get("data"):
            raise Refused(f"Cloudflare's usage could not be read: {str(answer.get('errors'))[:200]}: nothing deployed")
        return answer["data"]

    def upload(self, script, metadata, files):
        boundary = uuid.uuid4().hex
        parts = [("metadata", json.dumps(metadata).encode(), "application/json", None)]
        parts += [(name, data, kind, name) for name, data, kind in files]
        body = b""
        for name, data, kind, filename in parts:
            disposition = f'form-data; name="{name}"' + (f'; filename="{filename}"' if filename else "")
            body += f"--{boundary}\r\nContent-Disposition: {disposition}\r\nContent-Type: {kind}\r\n\r\n".encode()
            body += data + b"\r\n"
        body += f"--{boundary}--\r\n".encode()
        self.ask("PUT", f"workers/scripts/{script}", body, f"multipart/form-data; boundary={boundary}")


def token(args):
    value = os.environ.get("CLOUDFLARE_API_TOKEN", "")
    if not value and args.token_file:
        with open(args.token_file) as f:
            value = f.read()
    value = value.strip()
    if not value:
        raise Refused("no Cloudflare token: CLOUDFLARE_API_TOKEN or --token-file")
    return value


def live_state(cf, script):
    scripts = {s["id"]: s for s in cf.ask("GET", "workers/scripts")}
    if script not in scripts:
        raise Refused(f"{script} does not exist at Cloudflare; the first deploy is by hand (its deploy script)")
    settings = cf.ask("GET", f"workers/scripts/{script}/settings")
    return scripts[script], settings


def migrations(worker, live_tag):
    steps = worker.get("migrations", [])
    tags = [s["tag"] for s in steps]
    if not steps or (live_tag and live_tag == tags[-1]):
        return None
    if live_tag and live_tag not in tags:
        raise Refused(f"Cloudflare's migration tag {live_tag} is not in the declaration")
    todo = steps[tags.index(live_tag) + 1:] if live_tag else steps
    out = {"new_tag": tags[-1], "steps": [{k: v for k, v in s.items() if k != "tag"} for s in todo]}
    if live_tag:
        out["old_tag"] = live_tag
    return out


def prepare(name, worker, fleet, repo, settings, build):
    """What a deploy sends: (metadata without DEPLOYED, files, digest), or files None
    when the Worker is built and building is off"""
    live = {b["name"]: b for b in settings["bindings"]}
    bindings, decided = [], []
    for spec in worker["bindings"]:
        if spec.get("version"):
            continue
        sent, part = resolve(spec, fleet, repo, live.get(spec["name"]))
        if sent["type"] != spec["type"]:
            raise Refused(f"{name}: {spec['name']} changed type")
        bindings.append(sent)
        decided.append(part)
    files = modules(worker, repo, build)
    d = digest(worker, files, decided) if files is not None else None
    metadata = {
        "main_module": worker["main_module"],
        "compatibility_date": worker["compatibility_date"],
        "bindings": bindings,
        # secrets are set by hand and kept by name; their values never pass here
        "keep_bindings": ["secret_text"],
        # no request logs kept: Workers Logs and Logpush off
        "observability": {"enabled": False},
        "logpush": False,
    }
    return metadata, files, d


def deployed(settings):
    """(commit, digest) of the train's last deploy, or (None, None)"""
    for b in settings["bindings"]:
        if b["name"] == DEPLOYED and b["type"] == "plain_text":
            parts = b.get("text", "").split()
            if len(parts) == 2:
                return parts[0], parts[1]
    return None, None


def deployed_digest(settings):
    return deployed(settings)[1]


def newer_deployed(repo, rev, settings):
    """The deployed commit when it comes after `rev` on main: an older commit's
    checks can finish after a newer one's, and must not land over it"""
    have, _ = deployed(settings)
    if not have or not rev or have == rev:
        return None
    ancestor = subprocess.run(["git", "-C", repo, "merge-base", "--is-ancestor", rev, have], capture_output=True)
    return have if ancestor.returncode == 0 else None


def check(cf, name, worker, fleet, repo, settings, expect=None, version=None):
    """Every way the live Worker can differ from the declaration, as a list"""
    wrong = []
    script = worker["script"]
    live = {b["name"]: b for b in settings["bindings"]}
    declared = {s["name"]: s for s in worker["bindings"]}
    for spec in worker["bindings"]:
        have = live.get(spec["name"])
        if not have:
            wrong.append(f"binding {spec['name']} is missing")
            continue
        if have["type"] != spec["type"]:
            wrong.append(f"binding {spec['name']} is a {have['type']}, not a {spec['type']}")
            continue
        if spec.get("version"):
            if version is not None and have.get("text") != version:
                wrong.append(f"binding {spec['name']} is not this deploy's")
            continue
        try:
            want, _ = resolve(spec, fleet, repo, have)
        except Refused as e:
            wrong.append(str(e))
            continue
        for field in ("text", "class_name", "namespace_id", "service", "destination_address"):
            if field in want and have.get(field) != want[field]:
                wrong.append(f"binding {spec['name']}: {field} is not the declared one")
    for b in settings["bindings"]:
        if b["type"] == "secret_text":
            if b["name"] not in worker["secrets"] and b["name"] not in worker.get("optional_secrets", {}):
                wrong.append(f"secret {b['name']} is not declared")
        elif b["name"] not in declared and b["name"] != DEPLOYED:
            wrong.append(f"binding {b['name']} is not declared")
    for s in worker["secrets"]:
        if live.get(s, {}).get("type") != "secret_text":
            wrong.append(f"secret {s} is missing: set it by hand (wrangler secret put {s} --name {script})")
    # a secret the Worker runs without: said each time, never a failure
    for s, without in worker.get("optional_secrets", {}).items():
        if live.get(s, {}).get("type") != "secret_text":
            print(f"::notice title=release train::{name}: {s} is not set: {without}")
    if expect and deployed_digest(settings) != expect:
        wrong.append("the deployed digest is not this deploy's")
    if settings.get("compatibility_date") != worker["compatibility_date"]:
        wrong.append(f"compatibility date {settings.get('compatibility_date')}, declared {worker['compatibility_date']}")
    logs = cf.ask("GET", f"workers/scripts/{script}/script-settings")
    if logs.get("logpush"):
        wrong.append("Logpush is on")
    if (logs.get("observability") or {}).get("enabled"):
        wrong.append("Workers Logs is on")
    crons = sorted(s["cron"] for s in cf.ask("GET", f"workers/scripts/{script}/schedules").get("schedules", []))
    if crons != sorted(worker.get("crons", [])):
        wrong.append(f"crons {crons}, declared {sorted(worker.get('crons', []))}")
    sub = cf.ask("GET", f"workers/scripts/{script}/subdomain")
    if bool(sub.get("enabled")) != bool(worker.get("workers_dev")):
        wrong.append(f"workers.dev address {'on' if sub.get('enabled') else 'off'}, declared {'on' if worker.get('workers_dev') else 'off'}")
    try:
        domains = {d["hostname"]: d["service"] for d in cf.ask("GET", "workers/domains")}
        for host in worker.get("domains", []):
            if domains.get(host) != script:
                wrong.append(f"custom domain {host} does not go to {script}")
    except Refused as e:
        print(f"  {name}: custom domains not checked ({e})")
    return wrong


def healthy(worker, version):
    """[] once every health check answers as declared, polled up to HEALTH_WAIT seconds"""
    deadline = time.time() + HEALTH_WAIT
    while True:
        wrong = []
        for h in worker.get("health", []):
            sep = "&" if "?" in h["url"] else "?"
            # Cloudflare's bot rules refuse urllib's own name
            request = urllib.request.Request(
                f"{h['url']}{sep}fresh={int(time.time())}",
                headers={"Cache-Control": "no-cache", "User-Agent": "commonty-release-train"},
            )
            try:
                with urllib.request.urlopen(request, timeout=15) as r:
                    status, body = r.status, r.read(65536).decode("utf-8", "replace")
            except urllib.error.HTTPError as e:
                status, body = e.code, e.read(65536).decode("utf-8", "replace")
            except OSError as e:
                status, body = None, str(e)
            if status != h["status"]:
                wrong.append(f"{h['url']} answered {status}, not {h['status']}")
            elif "contains" in h and h["contains"] not in body:
                wrong.append(f"{h['url']} did not say {h['contains']!r}")
            elif "equals_binding" in h and version is not None and body.strip() != version:
                wrong.append(f"{h['url']} does not run this deploy yet")
        if not wrong or time.time() > deadline:
            return wrong
        time.sleep(5)


def answered(url):
    """What `url` answers to a POST of {} now, as JSON"""
    request = urllib.request.Request(url, data=b"{}", method="POST", headers={"Content-Type": "application/json", "User-Agent": "commonty-release-train"})
    with urllib.request.urlopen(request, timeout=30) as r:
        return json.load(r)


def no_way_back(name, worker, files, ask=answered, running=None):
    """Refuses code from before something the live Worker already serves and
    those who hear it never go back from (`no_way_back` in fleet/workers.json).
    Code that has it passes without a question; other code only when the live
    Worker is seen not to serve it yet. One that does not answer is judged by
    the code it runs (`running`): without the rule's code it serves nothing of
    it, and a broken Worker can be replaced"""
    for rule in worker.get("no_way_back", []):
        if any(rule["code"].encode() in data for _, data, _ in files):
            continue
        try:
            served = rule["field"] in ask(rule["url"])
        except (OSError, ValueError) as e:
            try:
                live = running() if running else b""
            except (OSError, Refused):
                live = b""
            if worker["main_module"].encode() in live and rule["code"].encode() not in live:
                print(f"{name}: the live one does not answer ({e}); the code it runs does not have {rule['code']!r} either")
                continue
            raise Refused(f"{name}: this version lacks {rule['code']!r}, and whether the live one serves it could not be read ({e}); not deployed. {rule['why']}") from None
        if served:
            raise Refused(f"{name}: NOT DEPLOYED, there is no way back to this version. The live one serves {rule['code']!r} and this one does not. {rule['why']}")


def one(cf, name, worker, fleet, repo, mode, rev, build):
    script = worker["script"]
    listed, settings = live_state(cf, script)
    metadata, files, d = prepare(name, worker, fleet, repo, settings, build)
    if files is None:
        print(f"{name}: not built (--no-build); bindings checked only")
    have = deployed_digest(settings)
    needed = files is not None and have != d
    if needed and mode in ("deploy", "dry-run"):
        no_way_back(name, worker, files, running=lambda: cf.code(script))
    if needed and mode in ("deploy", "dry-run"):
        newer = newer_deployed(repo, rev, settings)
        if newer:
            return [f"NOT DEPLOYED: {newer} is live, which comes after {rev}, and stays. To go back on purpose, give --repo a plain copy of that commit (git archive)"]
    if mode == "plan" or (mode == "deploy" and not needed) or mode == "verify" or files is None:
        if mode == "plan":
            print(f"{name}: {'deploy' if needed else 'up to date' if files is not None else 'unknown'}")
        wrong = check(cf, name, worker, fleet, repo, settings)
        if mode != "plan":
            wrong += healthy(worker, None)
        return wrong
    if mode == "dry-run":
        live = {b["name"]: b for b in settings["bindings"] if b["type"] != "secret_text"}
        for b in metadata["bindings"]:
            old = live.get(b["name"])
            if not old:
                print(f"{name}: would add binding {b['name']}")
            elif any(old.get(k) != b[k] for k in ("type", "text", "class_name", "namespace_id", "service", "destination_address") if k in b):
                print(f"{name}: would change binding {b['name']}")
        for n in live:
            if n not in {b["name"] for b in metadata["bindings"]} and n not in (DEPLOYED,) and not any(s.get("version") and s["name"] == n for s in worker["bindings"]):
                print(f"{name}: would drop binding {n} (not declared)")
        print(f"{name}: would deploy {d} ({'first deploy by the train' if have is None else 'changed'})")
        # what the deploy is for: said, not failed on
        for w in check(cf, name, worker, fleet, repo, settings):
            print(f"  now: {w}")
        return []
    # deploy, while Cloudflare's free day has room (budget.py): a deploy's
    # restarts and checks cost requests, and a burned day takes Workers down
    over = budget_hold(cf, name, os.environ.get("BUDGET_OVERRIDE", ""))
    if over:
        print(f"::warning title=release train::{name} not deployed: Cloudflare's free day is being burned ({'; '.join(over)})")
        return []
    migration = migrations(worker, listed.get("migration_tag"))
    if migration:
        metadata["migrations"] = migration
    stamp = f"{rev} {d}"
    metadata["bindings"].append({"type": "plain_text", "name": DEPLOYED, "text": stamp})
    version = None
    for attempt in range(1, UPLOADS + 1):
        if any(s.get("version") for s in worker["bindings"]):
            version = f"{d[:16]}-{int(time.time())}"
            metadata["bindings"] = [b for b in metadata["bindings"] if b["name"] != "VERSION"]
            metadata["bindings"].append({"type": "plain_text", "name": "VERSION", "text": version})
        cf.upload(script, metadata, files)
        metadata.pop("migrations", None)
        print(f"{name}: uploaded {d} (attempt {attempt})")
        wrong = healthy(worker, version)
        if not wrong or version is None:
            break
    crons = sorted(s["cron"] for s in cf.ask("GET", f"workers/scripts/{script}/schedules").get("schedules", []))
    if crons != sorted(worker.get("crons", [])):
        cf.ask("PUT", f"workers/scripts/{script}/schedules", json.dumps([{"cron": c} for c in worker.get("crons", [])]).encode())
    sub = cf.ask("GET", f"workers/scripts/{script}/subdomain")
    if bool(sub.get("enabled")) != bool(worker.get("workers_dev")):
        cf.ask("POST", f"workers/scripts/{script}/subdomain", json.dumps({"enabled": bool(worker.get("workers_dev"))}).encode())
    _, settings = live_state(cf, script)
    return wrong + check(cf, name, worker, fleet, repo, settings, expect=d, version=version)


def budget_hold(cf, name, override):
    """What holds this Worker's deploy back: nothing past the hold (an urgent
    dispatch, or held days past holds.py's cap), else budget.py's verdict"""
    if override in ("urgent", "cap"):
        print(f"::warning title=release train::{name} deploys past the budget hold ({override})")
        return []
    return budget_burning(cf)


def budget_burning(cf):
    """budget.py's verdict on today, with this run's token"""
    import datetime
    import importlib.util

    spec = importlib.util.spec_from_file_location("budget", os.path.join(os.path.dirname(os.path.abspath(__file__)), "budget.py"))
    budget = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(budget)
    now = datetime.datetime.now(datetime.timezone.utc)
    body = cf.ask_graphql(budget.query(cf.account, now.strftime("%Y-%m-%d")))
    day = (now - now.replace(hour=0, minute=0, second=0, microsecond=0)).total_seconds() / 86400
    return budget.burning(budget.totals(body), day)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mode", choices=["plan", "deploy", "verify"])
    p.add_argument("--only", action="append", help="one Worker by its name in fleet/workers.json")
    p.add_argument("--rev", default="", help="the commit deployed (recorded in DEPLOYED)")
    p.add_argument("--dry-run", action="store_true", help="say what a deploy would change; change nothing")
    p.add_argument("--no-build", action="store_true", help="skip the Workers that are built (wasm)")
    p.add_argument("--token-file")
    p.add_argument("--repo", default=ROOT)
    args = p.parse_args()
    declared, fleet = load(args.repo)
    names = args.only or list(declared["workers"])
    unknown = [n for n in names if n not in declared["workers"]]
    if unknown:
        raise Refused(f"not declared: {', '.join(unknown)}")
    mode = "dry-run" if args.mode == "deploy" and args.dry_run else args.mode
    if mode == "deploy" and len(args.rev) != 40:
        raise Refused("--rev must be the full commit deployed")
    if not os.environ.get("CLOUDFLARE_API_TOKEN") and not args.token_file and os.environ.get("GITHUB_ACTIONS"):
        # the release environment's secret is not set yet: nothing to deploy with
        print("::warning title=release train::no CLOUDFLARE_WORKERS_TOKEN in the release environment: no Worker deployed")
        return
    cf = Cloudflare(declared["account"], token(args))
    known = set(declared["workers"][n]["script"] for n in declared["workers"]) | set(declared.get("unmanaged", {}))
    stray = sorted(s["id"] for s in cf.ask("GET", "workers/scripts") if s["id"] not in known)
    failed = {}
    if stray:
        failed["account"] = [f"Workers not in fleet/workers.json: {', '.join(stray)}"]
    for w in failed.get("account", []):
        print(f"account: FAILED\n  {w}")
    for name in names:
        try:
            wrong = one(cf, name, declared["workers"][name], fleet, args.repo, mode, args.rev, not args.no_build)
        except (Refused, subprocess.CalledProcessError) as e:
            wrong = [str(e)]
        if wrong:
            failed[name] = wrong
        print(f"{name}: {'FAILED' if wrong else 'ok'}")
        for w in wrong:
            print(f"  {w}")
    if failed:
        sys.exit(1)


if __name__ == "__main__":
    try:
        main()
    except Refused as e:
        print(f"workers.py: {e}", file=sys.stderr)
        sys.exit(1)
