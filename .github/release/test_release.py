#!/usr/bin/env python3
"""The release train's rules: python3 -m unittest discover -s .github/release -p 'test_*.py'"""
import email.message
import http.client
import json
import os
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gate  # noqa: E402
import workers  # noqa: E402

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
REV = "c" * 40


def load_os():
    import importlib.util

    spec = importlib.util.spec_from_file_location("boxes", os.path.join(os.path.dirname(os.path.abspath(__file__)), "boxes.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run(name, number, status="completed", conclusion="success", **over):
    return {"path": f".github/workflows/{name}.yml", "display_title": name, "head_sha": REV, "event": "workflow_dispatch",
            "head_branch": "main", "head_repository": {"full_name": gate.REPO}, "id": number, "run_number": number,
            "status": status, "conclusion": conclusion, **over}


def facts(*runs):
    return {"branch": {"protected": True, "protection": {"required_status_checks": {"contexts": ["queue-tested"]}}},
            "tags": [{"ref": "refs/tags/main-old"}], "compared": {"status": "ahead"},
            "runs": [run(w, i) for i, w in enumerate(gate.WORKFLOWS, 1)] + list(runs)}


class Gate(unittest.TestCase):
    def test_six_complete_runs_that_passed_are_enough(self):
        self.assertIsNone(gate.judge(facts(), REV))

    def test_a_workflow_missing_pending_or_not_passed_refuses(self):
        for w in gate.WORKFLOWS:
            f = facts()
            f["runs"] = [r for r in f["runs"] if r["display_title"] != w]
            self.assertIn(f"{w}: no complete run", gate.judge(f, REV))
        for status, conclusion in (("queued", None), ("in_progress", None), ("completed", "failure"), ("completed", "cancelled"),
                                   ("completed", "skipped"), ("completed", None)):
            self.assertIn("vm: ", gate.judge(facts(run("vm", 90, status, conclusion)), REV))

    def test_the_newest_run_decides(self):
        bad, good = run("app", 90, conclusion="failure"), run("app", 91)
        self.assertIn("app: failure", gate.judge(facts(bad), REV))
        self.assertIsNone(gate.judge(facts(good, bad), REV))

    def test_only_a_complete_run_of_this_commit_on_main_counts(self):
        for over in ({"head_sha": "d" * 40}, {"event": "push"}, {"event": "pull_request"}, {"head_branch": "queue/7"},
                     {"head_branch": "app-v0.14"}, {"display_title": f"app queue/base {'a' * 40}"},
                     {"head_repository": {"full_name": "someone/Commonty"}}, {"path": ".github/workflows/other.yml"}):
            f = facts()
            f["runs"][0].update(over)
            self.assertIn("app: no complete run", gate.judge(f, REV), over)
        f = facts()
        f["runs"][-1].update(display_title="vm by hand storage-mixed")
        self.assertIn("vm: no complete run", gate.judge(f, REV))

    def test_only_a_commit_on_a_protected_main(self):
        for over in ({"compared": {"status": "diverged"}}, {"compared": {"status": "behind"}}, {"compared": {}},
                     {"tags": [{"ref": "refs/tags/main"}]}, {"branch": {"protected": False}},
                     {"branch": {"protected": True, "protection": {"required_status_checks": {"contexts": []}}}}):
            self.assertIsNotNone(gate.judge({**facts(), **over}, REV), over)

    def test_start_asks_only_for_what_is_missing(self):
        self.assertEqual(gate.to_start(facts(), REV, False), [])
        package = lambda p, n, *a: run("package", n, *a, display_title=f"package {p}")  # noqa: E731
        f = facts(run("vm", 90, conclusion="failure"), run("os", 91, "in_progress", None), package("linux-x86_64", 92),
                  package("darwin-aarch64", 93, "completed", "cancelled"))
        self.assertEqual(gate.to_start(f, REV, True), [["vm.yml"], *(["package.yml", "-f", f"platform={p}"] for p in (
            "windows-x86_64", "darwin-aarch64", "darwin-x86_64"))])

    def test_a_5xx_is_asked_again_and_any_other_answer_decides(self):
        import io
        import urllib.error
        from unittest import mock
        answers = [urllib.error.HTTPError("u", 502, "bad gateway", {}, None),
                   urllib.error.URLError("reset"), io.BytesIO(b'{"ok": true}')]

        def urlopen(request, timeout):
            a = answers.pop(0)
            if isinstance(a, Exception):
                raise a
            return a
        with mock.patch.object(gate.urllib.request, "urlopen", urlopen), mock.patch.object(gate.time, "sleep"):
            self.assertEqual(gate.GitHub("t").get("repos/x"), {"ok": True})
        answers = [urllib.error.HTTPError("u", 404, "not found", {}, None)]
        with mock.patch.object(gate.urllib.request, "urlopen", urlopen), mock.patch.object(gate.time, "sleep"):
            with self.assertRaises(gate.Refused):
                gate.GitHub("t").get("repos/x")
        answers = [urllib.error.HTTPError("u", 502, "bad gateway", {}, None) for _ in range(4)]
        with mock.patch.object(gate.urllib.request, "urlopen", urlopen), mock.patch.object(gate.time, "sleep"):
            with self.assertRaises(gate.Refused):
                gate.GitHub("t").get("repos/x")

    def test_gate_py_runs_alone_as_the_nightly_install_runs_it(self):
        # app/nightly/install.sh takes gate.py alone out of origin/main and runs it
        import shutil
        import socket
        import subprocess
        import time as clock
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        with tempfile.TemporaryDirectory() as d:
            shutil.copy(os.path.join(REPO, ".github/release/gate.py"), d)
            fake = subprocess.Popen([sys.executable, os.path.join(REPO, "tests/updates/github.py")],
                                    env={**os.environ, "PORT": str(port)}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                for _ in range(50):
                    try:
                        socket.create_connection(("127.0.0.1", port), timeout=1).close()
                        break
                    except OSError:
                        clock.sleep(0.1)
                env = {k: v for k, v in os.environ.items() if k not in ("GH_TOKEN", "GITHUB_TOKEN")}
                env.update(COMMONTY_GITHUB_API=f"http://127.0.0.1:{port}", GH_TOKEN="never-sent", PYTHONPATH="")
                results = {}
                for outcome in ("success", "failure", "queue"):
                    with open("/tmp/github-checks", "w") as fh:
                        fh.write(outcome)
                    results[outcome] = subprocess.run([sys.executable, "-I", os.path.join(d, "gate.py"), "check", REV],
                                                      cwd=d, env=env, capture_output=True, text=True)
            finally:
                fake.kill()
                fake.wait()
                with open("/tmp/github-checks", "w") as fh:
                    fh.write("success")
        self.assertEqual(results["success"].returncode, 0, results["success"].stdout + results["success"].stderr)
        self.assertNotEqual(results["failure"].returncode, 0)
        self.assertIn("proofs: failure", results["failure"].stdout + results["failure"].stderr)
        self.assertNotEqual(results["queue"].returncode, 0)
        self.assertIn("no complete run", results["queue"].stdout + results["queue"].stderr)

    def test_a_commit_id_is_whole(self):
        with self.assertRaises(gate.Refused):
            gate.check(None, "abc; rm -rf /")


class OsPlan(unittest.TestCase):
    def setUp(self):
        self.m = load_os()
        self.release = {"counter": 9, "created": 1000, "boxes": {"a": {}, "b": {}}}

    def test_once_a_night(self):
        go, why = self.m.decide(self.release, 1000 + 3600, 20, True, {}, {})
        self.assertFalse(go)
        self.assertIn("1 h ago", why)

    def test_nothing_changed_for_boxes_is_no_release(self):
        same = {"a": "/nix/store/x", "b": "/nix/store/y"}
        self.assertFalse(self.m.decide(self.release, 10**6, 20, True, same, dict(same))[0])
        go, why = self.m.decide(self.release, 10**6, 20, True, same, {"a": "/nix/store/x", "b": "/nix/store/z"})
        self.assertTrue(go)
        self.assertIn("b", why)
        self.assertTrue(self.m.decide(self.release, 10**6, 20, True, same, {"a": "/nix/store/x"})[0])

    def test_boxes_that_do_not_trust_the_key_get_nothing_signed_with_it(self):
        go, why = self.m.decide(self.release, 10**6, 20, False, {}, {"a": "1"})
        self.assertFalse(go)
        self.assertIn("do not trust the CD key", why)


class Budget(unittest.TestCase):
    def setUp(self):
        import importlib.util

        spec = importlib.util.spec_from_file_location("budget", os.path.join(os.path.dirname(os.path.abspath(__file__)), "budget.py"))
        self.b = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.b)

    def test_a_day_past_half_or_on_pace_is_burned(self):
        quiet = {"workerRequests": 10_000}
        self.assertEqual(self.b.burning(quiet, 0.5), [])
        self.assertTrue(self.b.burning({"workerRequests": 97_700}, 0.9))
        self.assertTrue(self.b.burning({"rowsWritten": 50_000}, 0.9))
        # 30% at 06:00 UTC is on pace for 120%
        self.assertTrue(self.b.burning({"kvWrites": 300}, 0.25))
        # not judged on pace in the first two hours
        self.assertEqual(self.b.burning({"kvWrites": 30}, 0.02), [])

    def test_the_same_limits_as_the_alerts_worker(self):
        import re

        with open(os.path.join(REPO, "workers/alerts/worker.js")) as f:
            js = f.read()
        block = js[js.index("export const FREE = {") : js.index("};", js.index("export const FREE = {"))]
        limits = {k: int(v.replace("_", "")) for k, v in re.findall(r"(\w+): ([\d_]+)", block)}
        self.assertEqual(limits, self.b.FREE)

    def test_totals_from_graphql(self):
        data = {"viewer": {"accounts": [{"w": [{"sum": {"requests": 5}}, {"sum": {"requests": 7}}],
                                         "o": [], "p": [{"sum": {"duration": 1, "rowsRead": 2, "rowsWritten": 3, "inboundWebsocketMsgCount": 40}}],
                                         "k": [{"dimensions": {"actionType": "read"}, "sum": {"requests": 9}},
                                               {"dimensions": {"actionType": "write"}, "sum": {"requests": 4}}]}]}}
        t = self.b.totals(data)
        self.assertEqual((t["workerRequests"], t["objectRequests"], t["kvReads"], t["kvWrites"]), (12, 2, 9, 4))


class Holds(unittest.TestCase):
    def setUp(self):
        import importlib.util

        spec = importlib.util.spec_from_file_location("holds", os.path.join(os.path.dirname(os.path.abspath(__file__)), "holds.py"))
        self.h = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.h)

    def comment(self, date, login="github-actions[bot]", body="Held, day 1 of 2"):
        return {"created_at": f"{date}T05:00:00Z", "user": {"login": login}, "body": body}

    def test_held_days_count_only_consecutive_days_and_only_the_train(self):
        c = self.comment
        self.assertEqual(self.h.held_days([], "2026-12-21"), 1)
        self.assertEqual(self.h.held_days([c("2026-12-20")], "2026-12-21"), 2)
        self.assertEqual(self.h.held_days([c("2026-12-18")], "2026-12-21"), 1)
        # someone else's comments, or the train's other words, never count
        self.assertEqual(self.h.held_days([c("2026-12-20", login="attacker")], "2026-12-21"), 1)
        self.assertEqual(self.h.held_days([c("2026-12-20", body="Room again")], "2026-12-21"), 1)
        # many holds in one day are one day
        self.assertEqual(self.h.held_days([c("2026-12-21"), c("2026-12-21")], "2026-12-21"), 1)

    def test_each_hold_has_an_issue_of_its_own_that_says_what_it_waits_for(self):
        titles = {self.h.TITLES[w].format(what=w) for w in ("workers", "os", "boxes")}
        self.assertEqual(len(titles), 3)
        self.assertIn("does not report", self.h.body("boxes"))
        self.assertIn("--urgent", self.h.body("boxes"))
        self.assertIn("Cloudflare", self.h.body("os"))
        self.assertNotIn("Cloudflare", self.h.body("boxes"))

    def test_two_nights_are_held_for_a_silent_box_and_the_second_says_the_third_goes(self):
        cap = self.h.CAPS["boxes"]
        go, said = self.h.decide(1, cap, "night")
        self.assertFalse(go)
        self.assertIn("in 2 nights", said)
        go, said = self.h.decide(2, cap, "night")
        self.assertFalse(go)
        self.assertIn("goes ahead regardless the next night", said)
        self.assertTrue(self.h.decide(3, cap)[0])
        # and the third night still sees the first two
        c = [self.comment("2026-12-19"), self.comment("2026-12-20")]
        asked = [x for x in c if x["created_at"] >= self.h.since("2026-12-21", cap)]
        self.assertTrue(self.h.decide(self.h.held_days(asked, "2026-12-21"), cap)[0])

    def test_the_cap_fires_however_many_comments_the_issue_has(self):
        old = [self.comment(f"2026-11-{d:02d}") for d in range(1, 29) for _ in range(6)]
        recent = [self.comment("2026-12-20")]
        self.assertGreater(len(old), 100)
        # only comments from CAP days back are asked for, so the count holds
        self.assertEqual(self.h.since("2026-12-21"), "2026-12-19T00:00:00Z")
        asked = [c for c in old + recent if c["created_at"] >= self.h.since("2026-12-21")]
        self.assertEqual(self.h.held_days(asked, "2026-12-21"), 2)
        self.assertTrue(self.h.decide(self.h.held_days(asked, "2026-12-21"))[0])

    def test_one_hold_comment_a_day(self):
        self.assertFalse(self.h.said_today([self.comment("2026-12-20")], "2026-12-21"))
        self.assertTrue(self.h.said_today([self.comment("2026-12-21")], "2026-12-21"))
        self.assertFalse(self.h.said_today([self.comment("2026-12-21", login="someone")], "2026-12-21"))

    def test_a_hold_is_capped(self):
        self.assertFalse(self.h.decide(1)[0])
        go, said = self.h.decide(self.h.CAP)
        self.assertTrue(go)
        self.assertIn("goes ahead", said)
        self.assertTrue(self.h.decide(self.h.CAP + 5)[0])

    def test_past_the_hold_the_budget_is_not_asked(self):
        class Never:
            account = "a"

            def ask_graphql(self, *_):
                raise AssertionError("asked Cloudflare's usage past the hold")

        for override in ("urgent", "cap"):
            self.assertEqual(workers.budget_hold(Never(), "users", override), [])
        with self.assertRaises(AssertionError):
            workers.budget_hold(Never(), "users", "")


class Declaration(unittest.TestCase):
    def setUp(self):
        self.declared, self.fleet = workers.load(REPO)

    def test_every_worker_says_where_its_code_is_and_how_to_tell_it_answers(self):
        for name, w in self.declared["workers"].items():
            self.assertTrue(w.get("health"), name)
            self.assertTrue("build" in w or w.get("modules"), name)
            for m in w.get("modules", []):
                self.assertTrue(os.path.isfile(os.path.join(REPO, m["path"])), m["path"])
            names = [b["name"] for b in w["bindings"]] + w["secrets"]
            self.assertEqual(len(names), len(set(names)), name)
            self.assertNotIn(workers.DEPLOYED, names)
            for spec in w["bindings"]:
                if spec["type"] == "plain_text":
                    sources = [k for k in ("text", "fleet", "boxes", "keep", "version") if k in spec]
                    self.assertEqual(len(sources), 1, (name, spec["name"]))
                if "fleet" in spec:
                    self.assertIn(spec["fleet"], self.fleet, (name, spec["name"]))

    def test_every_binding_resolves_from_the_repository(self):
        live = {"text": json.dumps({"release_keys": [], "admin_keys": [], "pins": ["kept"]}), "destination_address": "x@y"}
        for name, w in self.declared["workers"].items():
            for spec in w["bindings"]:
                if spec.get("version"):
                    continue
                sent, decided = workers.resolve(spec, self.fleet, REPO, live)
                self.assertEqual(sent["name"], spec["name"])
                self.assertNotIn("destination_address", decided)

    def test_every_worker_deployed_by_its_own_script_is_named_unmanaged(self):
        # the train fails on any Worker in the account it does not know
        # (commonty-crash and commonty-site held it back, 2026-12-22)
        import re
        declared, _ = workers.load(REPO)
        known = {w["script"] for w in declared["workers"].values()} | set(declared.get("unmanaged", {}))
        folder = os.path.join(REPO, "workers")
        for d in sorted(os.listdir(folder)):
            script = os.path.join(folder, d, "deploy.sh")
            if not os.path.exists(script):
                continue
            with open(script) as f:
                m = re.search(r"^name=(\S+)$", f.read(), re.M)
            self.assertIsNotNone(m, f"{d}/deploy.sh names no Worker (name=...)")
            self.assertIn(m.group(1), known, f"{m.group(1)} ({d}/deploy.sh) is not in fleet/workers.json")

    def test_kept_values_never_come_from_nowhere(self):
        spec = {"type": "send_email", "name": "MAIL", "keep": ["destination_address"]}
        with self.assertRaises(workers.Refused):
            workers.resolve(spec, self.fleet, REPO, None)
        with self.assertRaises(workers.Refused):
            workers.resolve(spec, self.fleet, REPO, {"type": "send_email", "name": "MAIL"})

    def test_deployment_keeps_its_pins_and_takes_its_keys_from_fleet_json(self):
        spec = {"type": "plain_text", "name": "DEPLOYMENT", "keep": ["text"], "json_fleet": {"release_keys": "releaseKeys"}}
        live = {"text": json.dumps({"control": 1, "release_keys": ["old"], "pins": [{"home": "kept"}]})}
        sent, decided = workers.resolve(spec, self.fleet, REPO, live)
        doc = json.loads(sent["text"])
        self.assertEqual(doc["release_keys"], self.fleet["releaseKeys"])
        self.assertEqual(doc["pins"], [{"home": "kept"}])
        self.assertEqual(list(doc), ["control", "release_keys", "pins"])
        # a pinned box's home is emptied, and nothing else of it; the field
        # stays for the controller before this one, and is not made up
        live = {"text": json.dumps({"pins": [{"node": {"id": 1, "home": "house"}, "origins": {}}]})}
        sent, _ = workers.resolve(spec, self.fleet, REPO, live)
        self.assertEqual(json.loads(sent["text"])["pins"], [{"node": {"id": 1, "home": ""}, "origins": {}}])
        live = {"text": json.dumps({"pins": [{"node": {"id": 1}}]})}
        sent, _ = workers.resolve(spec, self.fleet, REPO, live)
        self.assertEqual(json.loads(sent["text"])["pins"], [{"node": {"id": 1}}])
        self.assertNotIn("text", decided)

    def test_cis_release_key_reaches_no_worker_that_cannot_check_provenance(self):
        ci = [" ".join(k.split()[:2]) for k in self.fleet["releaseProvenance"]["keys"]]
        self.assertTrue(ci)
        self.assertFalse(any(" ".join(k.split()[:2]) in ci for k in self.fleet["releaseKeysPeople"]))
        for name, w in self.declared["workers"].items():
            for spec in w["bindings"]:
                fields = [spec.get("fleet")] + list(spec.get("json_fleet", {}).values())
                self.assertNotIn("releaseKeys", fields, (name, spec["name"]))
                self.assertNotEqual(spec.get("fleet"), "releaseKeysCi", (name, spec["name"]))
                if spec.get("fleet") == "releaseProvenance":
                    # the alerts Worker, which takes CI's releases only as the train announced them
                    self.assertEqual((name, spec["name"]), ("alerts", "CI_RELEASE_RULE"))
        # the controller gets CI's rule whole, which it checks provenance with
        dep = next(s for s in self.declared["workers"]["controller"]["bindings"] if s["name"] == "DEPLOYMENT")
        self.assertEqual(dep["json_fleet"]["provenance"], "releaseProvenance")

    def test_a_secret_the_worker_runs_without_is_said_and_never_fails(self):
        import contextlib
        import io
        users = self.declared["workers"]["users"]
        self.assertNotIn("ALLOWANCE_SEED", users["secrets"])
        self.assertIn("ALLOWANCE_SEED", users["optional_secrets"])

        class Quiet:
            def ask(self, method, path):
                return {"schedules": [], "result": []} if "schedules" in path else [] if path == "workers/domains" else {}

        def checked(secrets):
            live = [workers.resolve(s, self.fleet, REPO, None)[0] for s in users["bindings"]] + [{"type": "secret_text", "name": n} for n in secrets]
            said = io.StringIO()
            with contextlib.redirect_stdout(said):
                wrong = workers.check(Quiet(), "users", users, self.fleet, REPO, {"bindings": live, "compatibility_date": users["compatibility_date"]})
            return [w for w in wrong if "secret" in w], said.getvalue()

        wrong, said = checked(users["secrets"])
        self.assertEqual(wrong, [])
        self.assertIn("::notice", said)
        self.assertIn("ALLOWANCE_SEED is not set", said)
        # set, nothing is said; one it cannot run without, or one nobody
        # declared, still fails
        self.assertEqual(checked(users["secrets"] + ["ALLOWANCE_SEED"]), ([], ""))
        self.assertTrue(checked(["ALLOWANCE_SEED"])[0])
        self.assertTrue(checked(users["secrets"] + ["OTHER"])[0])

    def test_the_storage_worker_does_not_go_back_once_boxes_took_dated_lists(self):
        storage = self.declared["workers"]["storage"]
        code = storage["no_way_back"][0]["code"].encode()
        older, newer = [("storage/worker.js", b"// 0.46", "js")], [("storage/worker.js", b"x " + code, "js")]

        def never(url):
            raise AssertionError("asked")

        def away(url):
            raise OSError("no answer")

        # code that dates its list goes out whatever the live one does
        workers.no_way_back("storage", storage, newer, never)
        # code that does not: before any dated list was served, and not after
        workers.no_way_back("storage", storage, older, lambda url: {"boxes": []})
        with self.assertRaisesRegex(workers.Refused, "NOT DEPLOYED.*no box would accept any other box"):
            workers.no_way_back("storage", storage, older, lambda url: {"boxes": [], "at": 1, "mark": "m", "sig": "s"})
        with self.assertRaisesRegex(workers.Refused, "could not be read"):
            workers.no_way_back("storage", storage, older, away)
        # a live one that answers nothing: only its own code, read whole, lets
        # it be replaced
        main = storage["main_module"].encode()
        workers.no_way_back("storage", storage, older, away, lambda: main + b" // 0.47")
        for code_read in (lambda: main + b" " + code, lambda: b"", lambda: b"<html>", lambda: away("")):
            with self.assertRaisesRegex(workers.Refused, "could not be read"):
                workers.no_way_back("storage", storage, older, away, code_read)
        with self.assertRaisesRegex(workers.Refused, "NOT DEPLOYED"):
            workers.no_way_back("storage", storage, older, lambda url: {"sig": "s"}, lambda: main)
        # no other Worker is asked anything
        workers.no_way_back("mail", self.declared["workers"]["mail"], older, never)

    def test_the_code_a_worker_runs_counts_only_when_read_whole(self):
        whole = b'--b1\r\nContent-Disposition: form-data; name="worker.js"\r\n\r\n// code\r\n--b1--\r\n'

        def read(body, kind="multipart/form-data; boundary=b1"):
            answer = mock.MagicMock()
            answer.__enter__.return_value = answer
            answer.headers = email.message.Message()
            answer.headers["Content-Type"] = kind
            answer.read = body if callable(body) else lambda: body
            with mock.patch.object(workers.urllib.request, "urlopen", return_value=answer):
                return workers.Cloudflare("a", "t").code("s")

        def cut():
            raise http.client.IncompleteRead(b"")

        self.assertEqual(read(whole), whole)
        for body, kind in ((whole[:-10], "multipart/form-data; boundary=b1"), (whole, "application/javascript"), (b"", "multipart/form-data; boundary=b1"), (cut, "multipart/form-data; boundary=b1")):
            with self.assertRaisesRegex(workers.Refused, "not read whole"):
                read(body, kind)

    def test_an_older_commit_left_out_for_a_newer_one_is_a_failure_and_a_plain_copy_goes_back(self):
        import subprocess
        import tempfile
        from unittest import mock
        with tempfile.TemporaryDirectory() as repo, tempfile.TemporaryDirectory() as copy:
            def git(*args):
                return subprocess.run(["git", "-C", repo, "-c", "user.name=t", "-c", "user.email=t@t", *args], check=True, capture_output=True, text=True).stdout.strip()
            git("init", "-q")
            revs = []
            for n in ("older", "newer"):
                git("commit", "-q", "--allow-empty", "-m", n)
                revs.append(git("rev-parse", "HEAD"))
            older, newer = revs

            def deploy(folder, rev, live):
                settings = {"bindings": [{"type": "plain_text", "name": workers.DEPLOYED, "text": f"{live} other"}]}
                cf = mock.Mock(**{"ask.return_value": {}})
                with mock.patch.object(workers, "live_state", return_value=({}, settings)), \
                        mock.patch.object(workers, "prepare", return_value=({"bindings": []}, [("w.js", b"", "js")], "digest")), \
                        mock.patch.object(workers, "budget_hold", return_value=[]), \
                        mock.patch.object(workers, "healthy", return_value=[]), \
                        mock.patch.object(workers, "check", return_value=[]):
                    return workers.one(cf, "w", {"script": "w", "bindings": []}, {}, folder, "deploy", rev, True), cf.upload.called

            wrong, sent = deploy(repo, older, newer)
            self.assertFalse(sent)
            self.assertRegex(wrong[0], f"NOT DEPLOYED: {newer} is live")
            self.assertEqual(deploy(repo, newer, older), ([], True))
            self.assertEqual(deploy(copy, older, newer), ([], True))

    def test_fleet_lists_join_by_line(self):
        spec = {"type": "plain_text", "name": "K", "fleet": "adminKeys", "end": "\n"}
        sent, _ = workers.resolve(spec, {"adminKeys": ["a", "b"]}, REPO, None)
        self.assertEqual(sent["text"], "a\nb\n")

    def test_box_keys(self):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, "fleet/boxes"))
            for n, k in [("b", "K2\n"), ("a", "K1")]:
                with open(os.path.join(d, f"fleet/boxes/{n}.key"), "w") as f:
                    f.write(k)
            self.assertEqual(workers.box_keys(d), '{"a":{"tpm":"K1"},"b":{"tpm":"K2"}}')

    def test_migrations_only_from_the_tag_cloudflare_has(self):
        w = {"migrations": [{"tag": "v1", "new_sqlite_classes": ["A"]}, {"tag": "v2", "new_sqlite_classes": ["B"]}]}
        self.assertIsNone(workers.migrations(w, "v2"))
        self.assertEqual(workers.migrations(w, "v1"), {"old_tag": "v1", "new_tag": "v2", "steps": [{"new_sqlite_classes": ["B"]}]})
        self.assertEqual(len(workers.migrations(w, None)["steps"]), 2)
        with self.assertRaises(workers.Refused):
            workers.migrations(w, "v9")

    def test_the_digest_follows_code_and_repository_settings_only(self):
        w = self.declared["workers"]["unlock"]
        files = [("worker.js", b"x", "application/javascript+module")]
        one = workers.digest(w, files, [{"name": "A", "text": "1"}])
        self.assertEqual(one, workers.digest(w, list(files), [{"name": "A", "text": "1"}]))
        self.assertNotEqual(one, workers.digest(w, [("worker.js", b"y", files[0][2])], [{"name": "A", "text": "1"}]))
        self.assertNotEqual(one, workers.digest(w, files, [{"name": "A", "text": "2"}]))

    def test_the_train_keeps_no_logs(self):
        # tests/no-addresses.sh reads the same words in every deploy
        with open(os.path.join(REPO, ".github/release/workers.py")) as f:
            text = f.read().replace(" ", "")
        self.assertIn('"observability":{"enabled":False}', text)
        self.assertIn('"logpush":False', text)


if __name__ == "__main__":
    unittest.main()


class Workflow(unittest.TestCase):
    """What the threat list asks of release.yml (docs/design/repository-ci.md)"""

    def setUp(self):
        with open(os.path.join(REPO, ".github/workflows/release.yml")) as f:
            self.text = f.read()
        self.lines = self.text.splitlines()

    def test_every_action_is_pinned_to_a_commit(self):
        import re

        uses = [l.split("uses:", 1)[1].strip() for l in self.lines if "uses:" in l and not l.strip().startswith("#")]
        self.assertTrue(uses)
        for u in uses:
            self.assertRegex(u, r"^[\w.-]+/[\w.-]+@[0-9a-f]{40}(\s|$)", u)
        self.assertFalse(re.search(r"uses:\s*\./", self.text), "no local actions: they come from the commit built")

    def test_no_pull_request_trigger_and_no_permissions_by_default(self):
        on = self.text[self.text.index("\non:") : self.text.index("\npermissions:")]
        self.assertNotIn("pull_request", on)
        # a push to main alone: never a tag's, never another branch's
        self.assertEqual(on.count("push:"), 1)
        push = on[on.index("push:"):]
        self.assertTrue(push.startswith("push:\n    branches: [main]\n"), push[:60])
        self.assertNotIn("tags", on)
        self.assertIn("\npermissions: {}\n", self.text)

    def test_only_the_two_jobs_that_need_them_name_the_secrets_environment(self):
        import re

        jobs = re.split(r"\n  (?=[a-z][\w-]*:\n)", self.text[self.text.index("\njobs:") :])
        named = sorted(j.split(":", 1)[0] for j in jobs if "environment: release" in j)
        self.assertEqual(named, ["os", "workers"])
        for j in jobs:
            if "secrets." in j:
                self.assertIn("environment: release", j)

    def test_no_expression_is_written_into_a_shell_script(self):
        inside, indent = False, 0
        for n, line in enumerate(self.lines, 1):
            stripped = line.lstrip()
            depth = len(line) - len(stripped)
            if inside and stripped and depth <= indent:
                inside = False
            if inside:
                self.assertNotIn("${{", line, f"release.yml line {n}: an expression in a script; pass it through env")
            if stripped.startswith("run:") or stripped.startswith("- run:"):
                inside, indent = True, depth
                self.assertNotIn("${{", line, f"release.yml line {n}")

    def test_the_train_starts_on_a_merge_and_waits_for_no_run_of_main(self):
        # main runs no CI: the queue's run of the merged tree is over before
        # the merge, so the train starts on the push itself
        on = self.text[self.text.index("\non:\n"):self.text.index("\npermissions:")]
        self.assertIn("  push:\n    branches: [main]", on)
        self.assertNotIn("workflow_run", self.text)

    def test_only_an_urgent_dispatch_deploys_past_the_budget_and_a_plain_one_stays_dry(self):
        self.assertIn("urgent:\n        description:", self.text)
        self.assertIn("type: boolean\n        default: false", self.text)
        self.assertIn("(github.event_name == 'workflow_dispatch' && !inputs.urgent) && '--dry-run'", self.text)
        self.assertIn("if: steps.budget.outputs.override != 'hold'", self.text)
        # every hold is said, by both jobs, and lifted when it is over
        for what in ("workers", "os", "boxes"):
            self.assertEqual(self.text.count(f"holds.py held --what {what} "), 1, what)
            self.assertEqual(self.text.count(f"holds.py clear --what {what}\n"), 1, what)
        self.assertEqual(self.text.count("holds.py held --what"), 3)

    def test_the_box_os_asks_whether_every_box_is_up_before_it_builds_them(self):
        ask = self.text.index('commonty" alerts up --repo . --key "$key"')
        self.assertLess(ask, self.text.index('commonty" release --repo . --key "$key" --yes'))
        # held means nothing is signed; a question that failed is no "up"
        step = self.text[ask : self.text.index("signed=true", ask)]
        self.assertIn("grep -qx 'go=true' <<< \"$held\" || exit 0", step)
        self.assertIn('exit "$status"', step)

    def test_boxes_check_what_the_workflow_attests(self):
        """fleet.json's provenance rule names this very workflow, trigger and environment"""
        with open(os.path.join(REPO, "fleet/fleet.json")) as f:
            p = json.load(f)["releaseProvenance"]
        self.assertEqual(p["workflow"], "https://github.com/David-Bascom05/Commonty/.github/workflows/release.yml")
        self.assertEqual(p["ref"], "refs/heads/main")
        self.assertEqual(p["triggers"], ["schedule"])
        self.assertEqual(p["environment"], "release")
        self.assertIn("attest-build-provenance", self.text)
        self.assertIn("schedule:", self.text)
