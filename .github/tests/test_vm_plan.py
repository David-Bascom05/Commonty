"""Which VM tests take a machine, and how they share them (.github/vm-plan.py):
all but those whose machines are the very same as where they passed.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
The flake tests need nix; with VM_PLAN_NEEDS_NIX set (os.yml's checks)
they fail without it instead of being left out.
"""

import importlib.util
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

GITHUB = pathlib.Path(__file__).resolve().parent.parent


def load():
    spec = importlib.util.spec_from_file_location("vm_plan", GITHUB / "vm-plan.py")
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


DRIVER = "/nix/store/d-driver"
RAN = f"mkdir -p $out\n\n# mute\nexport LOGFILE=/dev/null\n\n{DRIVER}/bin/nixos-test-driver \\\n  -o $out \\\n  \n"


class Plan(unittest.TestCase):
    def test_a_test_that_does_more_than_run_its_driver_is_refused(self):
        m = load()
        for cmd, ok in ((RAN, True), (RAN + "touch $out/more\n", False), ("export X=1\n" + RAN, False),
                        (RAN.replace("-o $out", "-o $out --global-timeout 5"), False), (RAN.replace("d-driver", "e-driver"), False)):
            for shown in ({"derivations": {"x": {"env": {"buildCommand": cmd}}}, "version": 4},
                          {"/nix/store/x.drv": {"env": {"buildCommand": cmd}}}):
                with mock.patch.object(m, "sh", lambda *a: json.dumps(shown)):
                    self.assertIs(m.only_runs_its_driver("/nix/store/x.drv", DRIVER), ok, cmd)

    def machine(self, m, tests, builds=lambda drv: True, changed=()):
        """`make` for tests, then what each one's step would run"""
        def evaluated(ref, check):
            return {"test": "", "drv": f"/{check}.drv", "driver": f"/nix/store/{check[0] * 32}-{check}", "container": False}

        asked = [{"check": c, "part": p, "step": f"{c} {('x' if c in changed else c[0]) * 32}"} for c, p in tests]
        clean = {k: v for k, v in os.environ.items() if k != "GH_TOKEN"}
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, {**clean, "RUNNER_TEMP": d}, clear=True), mock.patch.object(m, "flake", lambda: "here"), \
                mock.patch.object(m, "evaluated", evaluated), mock.patch.object(m.subprocess, "run") as ran:
            m.make(asked)
            made = [c.args[0] for c in ran.call_args_list if c.args[0][:2] == ["nix", "build"]]
            ran.reset_mock()
            started = []
            for n in range(len(asked)):
                with mock.patch.object(m, "sh", lambda *a: "\n"), mock.patch.object(m.os.path, "exists", lambda p: builds(p)), \
                        mock.patch.object(m, "clear"), mock.patch.object(m.os, "chdir"), mock.patch.object(m.os, "execvp") as go:
                    try:
                        m.run(str(n))
                        started.append([a for a in go.call_args.args[1] if a.startswith("PART=") or a.endswith("nixos-test-driver")])
                    except SystemExit:
                        started.append(None)
            return made, started

    def test_a_machine_builds_once_and_runs_each_of_its_tests(self):
        m = load()
        tests = [("access", ""), ("releases-switch", "flat"), ("releases-switch", "signed")]
        with mock.patch.object(m, "only_runs_its_driver", lambda *a: True):
            made, started = self.machine(m, tests)
            self.assertEqual([[a for a in b if ".drv" in a] for b in made], [["/access.drv^*", "/releases-switch.drv^*"]])
            self.assertIn("--keep-going", made[0])
            self.assertEqual([s[0] for s in started], ["PART=", "PART=flat", "PART=signed"])
            self.assertIn("-access/", started[0][1])
            # one that did not build fails alone
            _, started = self.machine(m, tests, builds=lambda path: "access" not in path)
            self.assertEqual([s is None for s in started], [True, False, False])
            # its machines are not those that were looked up
            with self.assertRaises(SystemExit):
                self.machine(m, tests, changed=["access"])
        with mock.patch.object(m, "only_runs_its_driver", lambda *a: False), self.assertRaises(SystemExit):
            self.machine(m, tests)

    def test_a_check_with_no_driver_is_built_from_what_it_needs_and_then_run(self):
        m = load()
        t = {"test": "/nix/store/x.drv", "drv": "/nix/store/x.drv", "driver": f"/nix/store/{'x' * 32}-tv", "whole": True}
        shown = {"derivations": {"x.drv": {"inputs": {"drvs": {"a-app.drv": {"outputs": ["out"]}}}}}, "version": 4}
        clean = {k: v for k, v in os.environ.items() if k != "GH_TOKEN"}
        # evaluated with app/ there, which no VM test reads
        asked, seen = [{"name": "android-tv-vm", "check": "android-tv-vm", "part": "", "same": [], "passed": []}], []
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, {**clean, "RUNNER_TEMP": d, "GITHUB_OUTPUT": f"{d}/out"}, clear=True), \
                mock.patch.object(m, "flake", lambda: "whole"), mock.patch.object(m, "read_alone", lambda *a: "alone"), \
                mock.patch.object(m, "evaluated", lambda ref, check: seen.append(ref) or t):
            m.share(asked)
            (machine,) = json.loads(pathlib.Path(d, "out").read_text().partition("=")[2])
            self.assertEqual(seen, ["whole"])
            with mock.patch.object(m, "sh", lambda *a: "" if a[1] == "config" else json.dumps(shown)), \
                    mock.patch.object(m.subprocess, "run") as built, mock.patch.object(m.os, "execvp") as ran:
                m.make(machine["tests"])
                self.assertEqual([c.args[0][-1] for c in built.call_args_list], ["/nix/store/a-app.drv^out"])
                ran.assert_not_called()
                m.run("0")
                self.assertEqual(ran.call_args.args[1][-1], "/nix/store/x.drv^*")

    def test_a_test_that_would_see_the_token_does_not_run(self):
        m = load()
        with mock.patch.object(m, "sh", lambda *a: "github.com=x\n"), mock.patch.object(m.os, "execvp") as ran, self.assertRaises(SystemExit):
            m.run("0")
        with mock.patch.dict(os.environ, GH_TOKEN="x"), self.assertRaises(SystemExit):
            m.run("0")
        ran.assert_not_called()

    def share(self, m, asked, at_base=None):
        """The machines for what changes.py asked, git-vm's hash being all 1"""
        def evaluated(ref, check):
            return {"driver": f"/nix/store/{'1' * 32 if check == 'git-vm' else '2' * 32}-x"}

        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, RUNNER_TEMP=d, GITHUB_OUTPUT=f"{d}/out"), \
                mock.patch.object(m, "read_alone", lambda *a: "alone"), mock.patch.object(m, "evaluated", evaluated), \
                mock.patch.object(m, "before", lambda check, base: at_base), mock.patch.object(m.subprocess, "run", wraps=subprocess.run) as ran:
            ran.side_effect = lambda a, **k: mock.DEFAULT if a[:2] != ["git", "fetch"] else None
            m.share(asked)
            return json.loads(pathlib.Path(d, "out").read_text().partition("=")[2])

    def test_only_what_has_not_passed_takes_a_machine(self):
        m = load()

        def ask(passed, same=()):
            return [{"name": n, "check": n, "part": "", "same": list(same), "passed": passed} for n in ("git-vm", "mail-vm")]
        both = self.share(m, ask([]))
        self.assertEqual([s["step"] for g in both for s in g["tests"]], [f"git-vm {'1' * 32}", f"mail-vm {'2' * 32}"][::1 if both[0]["tests"][0]["check"] == "git-vm" else -1])
        self.assertEqual([g["names"] for g in self.share(m, ask(["1" * 32]))], ["mail-vm"])
        self.assertEqual(self.share(m, ask(["1" * 32, "2" * 32])), [])
        # a queued change that leaves a test's machines as they were
        self.assertEqual([g["names"] for g in self.share(m, ask([], ["b" * 40]), at_base=f"/nix/store/{'2' * 32}-x")], ["git-vm"])

    def test_every_test_is_on_one_machine_and_none_takes_too_many(self):
        m = load()
        folders, times = m.changes.tests(), json.loads((GITHUB / "vm-times.json").read_text())
        every = m.changes.parts_of([n for n in folders if not n.startswith("ci-vm-windows")], folders)
        for tests in (every, every[:1], every[5:12], [t for t in every if folders[t["check"]] == "git"]):
            got = m.shared(tests, folders, times)
            self.assertEqual(sorted(t["name"] for g in got for t in g), sorted(t["name"] for t in tests))
            # beside the full image's own machine
            self.assertLessEqual(len([g for g in got if g[0]["check"] != m.changes.IMAGE]), m.MACHINES)
            self.assertLessEqual(max(map(len, got)), m.SLOTS)
        self.assertEqual([len(g) for g in m.shared(every, folders, times) if any(t["check"] == m.changes.IMAGE for t in g)], [1])
        self.assertEqual(m.shared([], folders, times), [])
        # one nobody measured
        self.assertEqual(len(m.shared([{"name": "new", "check": "git-vm", "part": ""}], folders, times)), 1)

    def test_every_test_has_a_time(self):
        m = load()
        folders = m.changes.tests()
        names = {t["name"] for t in m.changes.parts_of([n for n in folders if not n.startswith("ci-vm-windows")], folders)}
        self.assertEqual(set(json.loads((GITHUB / "vm-times.json").read_text())), names)

    def test_the_workflow_has_a_step_for_each_test_of_a_machine(self):
        m, vm = load(), (GITHUB / "workflows/vm.yml").read_text()
        for n in range(m.SLOTS):
            self.assertEqual(vm.count(f"""      - name: ${{{{ matrix.machine.tests[{n}].step }}}}
        if: ${{{{ !cancelled() && steps.make.outcome == 'success' && matrix.machine.tests[{n}] }}}}
        run: python3 -P -B .github/vm-plan.py run {n}
"""), 1, n)
        self.assertNotIn(f"tests[{m.SLOTS}]", vm)
        # .github/queue.py beside it hides no module of Python's
        self.assertEqual(vm.count("vm-plan.py"), vm.count("python3 -P -B .github/vm-plan.py"))

    def test_side_by_side_keeps_to_the_memory_and_loses_nothing(self):
        m, now, most = load(), [0], [0]
        lock = m.threading.Lock()

        def do(name):
            with lock:
                now[0] += 3
                most[0] = max(most[0], now[0])
            m.time.sleep(0.01)
            with lock:
                now[0] -= 3
            if name == "bad":
                raise ValueError(name)
            return name.upper()
        with mock.patch.object(m, "memory", lambda: 7):
            self.assertEqual(m.side_by_side(dict.fromkeys("abcdef", 3), do), {c: c.upper() for c in "abcdef"})
            self.assertLessEqual(most[0], 7)
            with self.assertRaisesRegex(SystemExit, "bad"):
                m.side_by_side({"a": 3, "bad": 3}, do)
            # one that needs more than there is runs alone
            self.assertEqual(m.side_by_side({"a": 99}, do), {"a": "A"})


# a test whose derivation branches on what differs between two clones
FLAKE = """{
  outputs = { self }: {
    checks.x86_64-linux.t = derivation {
      name = "t"; system = "x86_64-linux"; builder = "/bin/sh";
      count = toString (self.revCount or 0);
      at = toString (self.lastModified or 0);
    };
  };
}
"""


@unittest.skipUnless(shutil.which("nix") or os.environ.get("VM_PLAN_NEEDS_NIX"), "no nix")
class Flake(unittest.TestCase):
    def test_every_clone_of_a_commit_names_the_same_drv(self):
        m = load()
        with tempfile.TemporaryDirectory() as d:
            env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "GITHUB_"))}
            env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@invalid",
                       GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@invalid",
                       NIX_CONFIG="experimental-features = nix-command flakes")

            def sh(*a, cwd=d):
                return subprocess.run(a, cwd=cwd, env=env, check=True, capture_output=True, text=True).stdout.strip()

            whole, shallow = os.path.join(d, "whole"), os.path.join(d, "shallow")
            sh("git", "init", "-q", "-b", "main", whole)
            pathlib.Path(whole, "flake.nix").write_text(FLAKE)
            sh("git", "add", "-A", cwd=whole)
            for n, at in enumerate(("2026-01-01T00:00:00Z", "2026-01-02T00:00:00Z")):
                env["GIT_COMMITTER_DATE"] = at
                sh("git", "commit", "-q", "--allow-empty", "-m", str(n), cwd=whole)
            sh("git", "clone", "-q", "--depth=1", f"file://{whole}", shallow)
            sha = sh("git", "rev-parse", "HEAD", cwd=whole)

            def drv(ref):
                return sh("nix", "eval", "--raw", "--no-write-lock-file", f"{ref}#checks.x86_64-linux.t.drvPath")

            self.assertEqual(drv(m.flake(whole, sha)), drv(m.flake(shallow, sha)))
            # without the helper's form the whole clone counts its commits
            self.assertNotEqual(drv(f"git+file://{whole}?rev={sha}"), drv(m.flake(whole, sha)))
            # another commit's time is another derivation: it runs
            first = sh("git", "rev-parse", "HEAD~1", cwd=whole)
            self.assertNotEqual(drv(m.flake(whole, first)), drv(m.flake(whole, sha)))


if __name__ == "__main__":
    unittest.main()
