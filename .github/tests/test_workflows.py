"""The VM tests' workflows: GitHub's own runners, every test once, a failure fails.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""

import pathlib
import re
import unittest

GITHUB = pathlib.Path(__file__).resolve().parent.parent
WORKFLOWS = GITHUB / "workflows"


def jobs(text):
    """Each job's id and its lines, from a workflow's `jobs:` block."""
    block = text.split("\njobs:\n", 1)[1]
    out = {}
    for part in re.split(r"\n(?=  [a-z][a-z0-9_-]*:\n)", "\n" + block):
        head = re.match(r"\s*([a-z][a-z0-9_-]*):\n", part)
        if head:
            out[head.group(1)] = part
    return out


class Workflows(unittest.TestCase):
    def test_no_workflow_runs_on_a_machine_of_our_own(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            # what a workflow does, not what its comments say
            text = "\n".join(l for l in path.read_text().splitlines() if not l.lstrip().startswith("#"))
            self.assertNotIn("pull_request_target", text, path.name)
            self.assertNotIn("self-hosted", text, path.name)
            self.assertNotIn("kvm\"]", text, path.name)

    def test_every_vm_test_runs_once_on_its_own_runner(self):
        vm = jobs((WORKFLOWS / "vm.yml").read_text())["vm"]
        self.assertIn("runs-on: ubuntu-24.04", vm)
        self.assertIn("fail-fast: false", vm)
        self.assertNotIn("max-parallel", vm)
        self.assertRegex(vm, r"\n    timeout-minutes: (\d+|\$\{\{ .* \d+ \|\| \d+ \}\})\n")
        self.assertIn("check: ${{ fromJSON(needs.list.outputs.checks) }}", vm)
        # KVM opened to the Nix build users, and Nix told it is there
        self.assertIn('KERNEL=="kvm"', vm)
        self.assertRegex(vm, r"system-features = .*\bkvm\b")
        self.assertRegex(vm, r"system-features = .*\bnixos-test\b")

    def test_vm_required_fails_for_anything_but_success(self):
        required = jobs((WORKFLOWS / "vm.yml").read_text())["vm-required"]
        self.assertIn("if: always()", required)
        self.assertIn("needs: [list, vm]", required)
        self.assertIn('test "$VM" = success', required)
        self.assertIn('test "$LIST" = success', required)

    # The Windows guest tests run in a job of their own that vm-required does
    # not wait for, until their guest stops hanging in its firmware on
    # GitHub's Xeon 6975P-C runners; every other VM test gates
    def test_only_the_windows_guest_tests_stand_outside_vm_required(self):
        text = (WORKFLOWS / "vm.yml").read_text()
        js = jobs(text)
        self.assertIn("check: ${{ fromJSON(needs.list.outputs.windows) }}", js["vm-windows"])
        self.assertIn('select(startswith("ci-vm-windows"))', js["list"])
        self.assertIn('select(startswith("ci-vm-windows") | not)', js["list"])
        self.assertNotIn("vm-windows", js["vm-required"])
        # the same machine, KVM and steps as the gating job
        strip = lambda j: re.sub(r"\n    timeout-minutes: .*|\n    # the Windows tests.*|\n        check: .*", "", j.split("\n", 1)[1])
        self.assertEqual(strip(js["vm"]), strip(js["vm-windows"]))

    def test_a_draft_runs_no_vm_test_and_no_gate(self):
        text = (WORKFLOWS / "vm.yml").read_text()
        js = jobs(text)
        self.assertIn("types: [opened, synchronize, reopened, ready_for_review]", text)
        self.assertIn("if: github.event.pull_request.draft != true", js["list"])
        self.assertIn("if: always() && github.event.pull_request.draft != true", js["vm-required"])

    # Drafts start no job (docs/design/ci.md, Drafts): every job of every
    # workflow a pull request starts is skipped on a draft, by its own `if`,
    # or because a job it needs is and nothing (always(), !cancelled(),
    # failure()) makes it run anyway. A trigger on pushes takes
    # ready_for_review too, which starts the full run
    def test_every_pull_request_workflow_starts_no_job_on_a_draft(self):
        guard = "github.event.pull_request.draft != true"
        checked = 0
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = "\n".join(l for l in path.read_text().splitlines() if not l.lstrip().startswith("#"))
            on = text.split("\non:\n", 1)[1].split("\n\n", 1)[0]
            if not re.search(r"^  pull_request:", on, re.M):
                continue
            checked += 1
            types = re.search(r"^  pull_request:\n    types: \[(.*)\]", on, re.M)
            self.assertTrue(types, f"{path.name}: pull_request without types runs on every draft push")
            if "synchronize" in types.group(1):
                self.assertIn("ready_for_review", types.group(1), path.name)
            js = jobs(text)
            safe = {}

            def skipped(name, seen=()):
                if name in safe:
                    return safe[name]
                job = js[name]
                cond = re.search(r"^    if: (>-\n(?:      .*\n?)+|.*)$", job, re.M)
                cond = cond.group(1) if cond else ""
                needs = re.search(r"^    needs: (\[.*\]|\S+)$", job, re.M)
                needs = re.findall(r"[a-z][a-z0-9_-]*", needs.group(1)) if needs else []
                if guard in cond:
                    ok = True
                elif re.search(r"always\(\)|cancelled\(\)|failure\(\)", cond):
                    # forced to run whatever its needs did: only a push or
                    # schedule job stands without the guard
                    ok = "||" not in cond and "github.event_name == 'push'" in cond
                else:
                    ok = any(skipped(n, seen + (name,)) for n in needs if n not in seen)
                safe[name] = ok
                return ok

            for name in js:
                self.assertTrue(skipped(name), f"{path.name}: job {name} starts on a draft")
        self.assertGreaterEqual(checked, 7)

    def test_a_vm_test_is_never_advisory_retried_or_skipped(self):
        for name in ["check.yml", "vm.yml"]:
            text = (WORKFLOWS / name).read_text().lower()
            for word in ["advisory", "inconclusive", "retry", "continue-on-error", "--keep-going", "skip"]:
                self.assertNotIn(word, text, name)

    def test_only_main_saves_a_cache(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = path.read_text()
            for match in re.finditer(r"\n( *)- (?:if: (.*)\n\1  )?uses: actions/cache/save@", text):
                self.assertIn("github.ref == 'refs/heads/main'", match.group(2) or "", path.name)
            self.assertNotRegex(text, r"uses: actions/cache@", f"{path.name}: restore and save apart")


if __name__ == "__main__":
    unittest.main()
