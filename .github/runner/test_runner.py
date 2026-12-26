"""The KVM runner's guards: which jobs can reach it, and how it is run.

python3 -m unittest discover -s .github/runner -p 'test_*.py'
"""

import os
import pathlib
import re
import subprocess
import tempfile
import unittest

GITHUB = pathlib.Path(__file__).resolve().parent.parent
RUNNER = GITHUB / "runner"
WORKFLOWS = GITHUB / "workflows"
FORK_GUARD = "github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository"


def jobs(text):
    """Each job's id and its lines, from a workflow's `jobs:` block."""
    block = text.split("\njobs:\n", 1)[1]
    out = {}
    for part in re.split(r"\n(?=  [a-z][a-z0-9_-]*:\n)", "\n" + block):
        head = re.match(r"\s*([a-z][a-z0-9_-]*):\n", part)
        if head:
            out[head.group(1)] = part
    return out


def triggers(text):
    return text.split("\non:\n", 1)[1].split("\n\n", 1)[0]


class Workflows(unittest.TestCase):
    # Since #311 (2026-12-17) the VM tests run on GitHub's own runners, and
    # no job reaches this runner: these scripts set one up again should the
    # VM tests come back to a box of ours. A job that names it must be one
    # no fork can start
    def test_no_job_reaches_the_kvm_runner_and_one_that_did_would_be_guarded(self):
        reached = []
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = path.read_text()
            # used, not named in a comment (queue.yml says why it does not)
            code = "\n".join(l.split("#", 1)[0] for l in text.splitlines())
            self.assertNotIn("pull_request_target", code, path.name)
            for job, body in jobs(text).items():
                if "kvm" not in body.split("runs-on:", 1)[-1].split("\n", 1)[0]:
                    continue
                reached.append(f"{path.name}:{job}")
                on = triggers(text)
                if "pull_request" in on or "push" in on:
                    self.assertIn(f"if: {FORK_GUARD}", body, f"{path.name}:{job} lacks the fork guard")
                else:
                    self.assertEqual(on.strip(), "workflow_dispatch:" + on.split("workflow_dispatch:", 1)[1], path.name)
        self.assertEqual(reached, [])

    # vm.yml as it is now: dispatched only (the merge queue's runs and runs by
    # hand; no pull request, so no fork), on GitHub's runners. Its gate takes a
    # machine only to say red: when changes failed, or a needed job failed or
    # was cancelled; when all is well it is skipped and takes no machine
    def test_vm_required_fails_for_anything_but_every_test_passed(self):
        text = (WORKFLOWS / "vm.yml").read_text()
        on = triggers(text)
        self.assertTrue(on.strip().startswith("workflow_dispatch:"), on)
        self.assertNotIn("pull_request", on)
        self.assertNotIn("push", on)
        required = jobs(text)["vm-required"]
        self.assertIn("needs: [changes, vm]", required)
        cond = re.search(r"(?m)^    if: \$\{\{(.*)\}\}\s*$", required)
        self.assertIsNotNone(cond, "vm-required has no if:")
        # the condition, read as GitHub reads it for this job's two needs
        expr = cond.group(1)
        for a, b in (("!cancelled()", "True"), ("&&", " and "), ("||", " or "),
                     ("needs.changes.result", "changes"),
                     ("contains(needs.*.result, 'failure')", "('failure' in results)"),
                     ("contains(needs.*.result, 'cancelled')", "('cancelled' in results)")):
            expr = expr.replace(a, b)
        self.assertNotRegex(expr, r"needs\.|contains\(|\$\{", f"an unread part in: {cond.group(1)}")
        gate = required.split("run: |\n", 1)[1].split("\n\n", 1)[0]
        for changes, vm, red in (
                ("success", "success", False), ("success", "skipped", False),
                ("success", "failure", True), ("success", "cancelled", True),
                ("failure", "skipped", True), ("skipped", "skipped", True),
                ("cancelled", "skipped", True)):
            results = [changes, vm]
            runs = eval(expr, {}, {"changes": changes, "results": results})
            self.assertEqual(runs, red, ("takes a machine" if runs else "is skipped", changes, vm))
            if runs:
                ran = subprocess.run(["bash", "-e", "-c", gate], stdout=subprocess.DEVNULL,
                                     env={"PATH": os.environ["PATH"], "CHANGES": changes, "RESULTS": " ".join(results)})
                self.assertNotEqual(ran.returncode, 0, ("ran and did not say red", changes, vm))
        self.assertIn("runs-on: ubuntu-24.04", jobs(text)["vm"])

    def test_a_vm_test_is_never_advisory_or_inconclusive(self):
        for name in ["check.yml", "vm.yml"]:
            text = (WORKFLOWS / name).read_text().lower()
            for word in ["advisory", "inconclusive", "authenticamd", "rate limit", "throttled", "retry"]:
                self.assertNotIn(word, text, name)
        self.assertFalse((GITHUB / "run-check.sh").exists())


class Setup(unittest.TestCase):
    def test_scripts_parse(self):
        for name in ["setup.sh", "register", "clean", "prepare"]:
            subprocess.run(["bash", "-n", str(RUNNER / name)], check=True)

    def test_the_unit_is_unprivileged_one_job_and_memory_bounded(self):
        unit = (RUNNER / "commonty-gh-runner.service").read_text()
        for line in ["User=gh-runner", "SupplementaryGroups=kvm", "MemorySwapMax=0", "NoNewPrivileges=yes",
                     "ExecStartPre=+/usr/local/lib/commonty-gh-runner/register", "Restart=always",
                     "KillMode=control-group", "ProtectProc=invisible",
                     "ExecStart=/var/lib/gh-runner/runner/run.sh"]:
            self.assertIn(f"\n{line}\n", unit)
        memory = re.search(r"\nMemoryMax=(\d+)G\n", unit)
        self.assertTrue(memory and int(memory.group(1)) <= 8, "MemoryMax missing or above 8G")
        setup = (RUNNER / "setup.sh").read_text()
        self.assertRegex(setup, r"\nsha256=[0-9a-f]{64}\n")
        self.assertIn("sha256sum -c", setup)
        self.assertIn("nix-daemon has no MemoryMax", setup)
        self.assertIn("is not a plain directory", setup)
        for deny in ["/etc/cron.deny", "/etc/at.deny"]:
            self.assertIn(deny, setup)
        self.assertIn("loginctl disable-linger gh-runner", setup)

    def test_no_secret_on_a_command_line(self):
        register = (RUNNER / "register").read_text()
        # the key goes to curl on stdin, the registration token to config.sh
        # in the environment of root's own process
        self.assertIn("curl -fsS -X POST -H @-", register)
        self.assertIn("printf 'Authorization: Bearer %s\\n' \"$(<\"$key\")\"", register)
        self.assertNotRegex(register, r"\bcat\b[^>]*\$key")
        for name in ["register", "prepare", "clean"]:
            self.assertNotIn("--token", (RUNNER / name).read_text(), name)
        self.assertIn("ps -u gh-runner -o pid=", register)
        self.assertNotRegex(register, r"\bpkill\b|\bkillall\b")
        for line in register.splitlines():
            if "runuser" in line:
                self.assertNotRegex(line, r"(?i)token", line)

    # register end to end with stand-ins for GitHub, the runner and runuser:
    # gh-runner's side never sees the token or the key, a link planted in its
    # home is never followed, and the runner gets its identity files
    def test_register_keeps_the_token_from_gh_runner_and_follows_no_link(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary)
            home, outside, bin_, lib = root / "home", root / "outside", root / "bin", root / "lib"
            for d in [home, outside, bin_, lib]:
                d.mkdir()
            (outside / "precious").write_text("keep")
            (home / "runner").mkdir()
            (home / "runner" / ".runner").symlink_to(outside / "precious")
            (home / "planted").symlink_to(outside)
            key = root / "key"
            key.write_text("SECRET-KEY")
            log = root / "log"
            stubs = {
                "ps": "#!/bin/bash\n",
                "hostname": "#!/bin/bash\necho box\n",
                # what gh-runner's side is given: its environment and arguments
                "runuser": '#!/bin/bash\n{ env; echo "ARGS $*"; } >>"$LOG.gh"\nshift 3\nexec "$@"\n',
                "curl": '#!/bin/bash\necho "ARGS $*" >>"$LOG.argv"\ngrep -q "Bearer SECRET-KEY" || exit 9\necho \'{"token":"SECRET-REG"}\'\n',
            }
            for name, text in stubs.items():
                (bin_ / name).write_text(text)
                (bin_ / name).chmod(0o755)
            pristine = root / "pristine"
            pristine.mkdir()
            (pristine / "config.sh").write_text('#!/bin/bash\necho "$ACTIONS_RUNNER_INPUT_TOKEN" >"$LOG.root"\n'
                                                'echo "ARGS $*" >>"$LOG.argv"\nfor f in .runner .credentials .credentials_rsaparams; do echo "id $f" >$f; done\n')
            (pristine / "config.sh").chmod(0o755)
            (pristine / "run.sh").write_text("pristine")
            tarball = root / "runner.tar.gz"
            subprocess.run(["tar", "-czf", str(tarball), "-C", str(pristine), "."], check=True)
            for name in ["prepare"]:
                (lib / name).write_text((RUNNER / name).read_text())
                (lib / name).chmod(0o755)
            env = {"PATH": f"{bin_}:/usr/bin:/bin", "RUNNER_HOME": str(home), "RUNNER_TARBALL": str(tarball),
                   "RUNNER_LIB": str(lib), "RUNNER_KEY": str(key), "LOG": str(log), "TMPDIR": str(root)}
            run = subprocess.run(["bash", str(RUNNER / "register")], env=env, capture_output=True, text=True)
            self.assertEqual(run.returncode, 0, run.stderr)
            self.assertEqual((outside / "precious").read_text(), "keep")
            self.assertEqual(sorted(p.name for p in outside.iterdir()), ["precious"])
            self.assertEqual((home / "runner" / ".credentials").read_text(), "id .credentials\n")
            self.assertFalse((home / "runner" / ".runner").is_symlink())
            gh_side = (root / "log.gh").read_text() + "".join(
                p.read_text(errors="replace") for p in home.rglob("*") if p.is_file())
            for secret in ["SECRET-REG", "SECRET-KEY"]:
                self.assertNotIn(secret, gh_side)
                self.assertNotIn(secret, (root / "log.argv").read_text())
            self.assertEqual((root / "log.root").read_text(), "SECRET-REG\n", "root's config.sh had the token")
            self.assertEqual([p.name for p in root.iterdir() if p.name.startswith("tmp")], [], "root's private copy is removed")

    # a job's planted links are removed, never followed, and the next job
    # starts from the pristine runner
    def test_prepare_empties_the_home_without_following_links(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary)
            home, outside = root / "home", root / "outside"
            home.mkdir()
            outside.mkdir()
            (outside / "precious").write_text("keep")
            (home / "runner").mkdir()
            (home / "runner" / "_diag").symlink_to(outside)
            (home / "runner" / "run.sh").write_text("changed by a job")
            (home / ".bashrc").write_text("persist")
            (home / "link").symlink_to(outside / "precious")
            locked = home / "work" / "locked"
            locked.mkdir(parents=True)
            (locked / "f").write_text("x")
            locked.chmod(0)
            pristine = root / "pristine"
            pristine.mkdir()
            (pristine / "run.sh").write_text("pristine")
            tarball = root / "runner.tar.gz"
            subprocess.run(["tar", "-czf", str(tarball), "-C", str(pristine), "run.sh"], check=True)
            env = {"PATH": "/usr/bin:/bin", "RUNNER_HOME": str(home), "RUNNER_TARBALL": str(tarball)}
            subprocess.run(["bash", str(RUNNER / "prepare")], env=env, check=True)
            self.assertEqual((outside / "precious").read_text(), "keep")
            self.assertEqual(sorted(p.name for p in home.iterdir()), ["runner", "work"])
            self.assertEqual((home / "runner" / "run.sh").read_text(), "pristine")
            self.assertEqual(list((home / "work").iterdir()), [])


if __name__ == "__main__":
    unittest.main()
