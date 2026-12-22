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
        # a bounded share of the account's twenty jobs, so the queue's other
        # workflows and main's are not starved
        self.assertIn("max-parallel: 10", vm)
        self.assertIn("max-parallel: 1", jobs((WORKFLOWS / "vm.yml").read_text())["vm-windows"])
        self.assertRegex(vm, r"\n    timeout-minutes: (\d+|\$\{\{ .* \d+ \|\| \d+ \}\})\n")
        self.assertIn("check: ${{ fromJSON(needs.list.outputs.checks) }}", vm)
        # KVM opened to the Nix build users, and Nix told it is there
        self.assertIn('KERNEL=="kvm"', vm)
        self.assertRegex(vm, r"system-features = .*\bkvm\b")
        self.assertRegex(vm, r"system-features = .*\bnixos-test\b")

    def test_vm_required_fails_for_anything_but_success(self):
        required = jobs((WORKFLOWS / "vm.yml").read_text())["vm-required"]
        self.assertIn("if: always()", required)
        self.assertIn("needs: [changes, list, vm]", required)
        self.assertIn('test "$CHANGES" = success', required)
        # only a change no VM test reads passes without them, and never on main
        self.assertIn('if [ "$NEEDED" != true ] && [ "$MAIN" != true ]; then', required)
        self.assertIn("MAIN: ${{ github.ref == 'refs/heads/main' }}", required)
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
        strip = lambda j: re.sub(r"\n    timeout-minutes: .*|\n    needs: .*|\n    # .*|\n    continue-on-error: true|\n    if: .*|\n      # .*|\n      max-parallel: .*|\n        check: .*", "", "\n" + j.split("\n", 1)[1])
        # never on the queue's runs, which wait for the whole run
        self.assertIn("if: ${{ !startsWith(github.ref, 'refs/heads/queue/') }}", js["vm-windows"])
        self.assertEqual(strip(js["vm"]), strip(js["vm-windows"]))
        # no test job writes anything another run reads: the tests that run
        # as root on the runner hold no such token (.github/vm-plan.py)
        for job in ("vm", "vm-windows"):
            self.assertNotIn("upload-artifact", js[job])
            self.assertNotIn("checks: write", js[job])
        self.assertIn("      checks: write\n", js["list"])
        self.assertNotIn("checks: write", text.split("\njobs:\n", 1)[0])

    # A merge queue means one pull request gets runs (David, 2026-12-22):
    # pushing to a pull request, draft or ready, starts no test. The heavy
    # workflows run for the queue's dispatches, main, schedules and by hand,
    # never on pull_request (docs/design/ci.md, Merge queue). Only the label's
    # workflow listens to pull requests, and it only starts the queue
    def test_no_test_workflow_runs_on_a_pull_request(self):
        listening = []
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = "\n".join(l for l in path.read_text().splitlines() if not l.lstrip().startswith("#"))
            on = text.split("\non:\n", 1)[1].split("\n\n", 1)[0]
            if re.search(r"^  pull_request", on, re.M):
                listening.append(path.name)
        self.assertEqual(listening, ["queue-label.yml"])
        label = (WORKFLOWS / "queue-label.yml").read_text()
        self.assertIn("types: [labeled]", label)
        self.assertNotIn("actions/checkout", label)

    # every workflow the queue gates on carries its base in the run name the
    # queue checks, and the vm changes job runs the workflows' and the
    # queue's own tests on every run
    def test_the_gated_workflows_name_their_base_and_run_the_rules(self):
        for name in ["app.yml", "os.yml", "proofs.yml", "deps.yml", "storage.yml", "vm.yml"]:
            text = (WORKFLOWS / name).read_text()
            self.assertIn("run-name: ${{ inputs.base && format('{0} queue/base {1}', github.workflow, inputs.base) || '' }}", text, name)
            self.assertNotIn("draft", text, name)
        changes = jobs((WORKFLOWS / "vm.yml").read_text())["changes"]
        self.assertNotIn("\n    if:", changes)
        self.assertIn("python3 -m unittest discover -s .github/tests -p 'test_*.py'", changes)
        self.assertIn("bash tests/ci/queue.sh", changes)

    def test_what_a_dispatch_by_hand_asks_for_is_not_asked_of_the_queue(self):
        # the queue dispatches too, with a base: storage's readiness step,
        # made to fail while gaps are declared, took #363 out (2026-12-22)
        for name in ("app", "os", "proofs", "deps", "storage", "vm"):
            for line in (WORKFLOWS / f"{name}.yml").read_text().splitlines():
                if re.match(r"\s*(- )?if:.*workflow_dispatch", line):
                    self.assertIn("inputs.base", line, f"{name}.yml: {line.strip()}")

    # the plan is main's own code, and a change to .github runs every test
    def test_a_change_never_decides_its_own_skips(self):
        lst = jobs((WORKFLOWS / "vm.yml").read_text())["list"]
        self.assertIn('git show origin/main:.github/vm-plan.py > "$RUNNER_TEMP/vm-plan.py"', lst)
        self.assertIn("if ! git diff --quiet origin/main HEAD -- .github; then", lst)
        self.assertNotIn("python3 .github/vm-plan.py", lst)

    def test_a_vm_test_is_never_advisory_retried_or_skipped(self):
        for name in ["check.yml", "vm.yml"]:
            text = (WORKFLOWS / name).read_text()
            # the Windows guest tests alone may fail without failing the run
            if name == "vm.yml":
                self.assertIn("continue-on-error: true", jobs(text)["vm-windows"])
                text = text.replace(jobs(text)["vm-windows"], "")
                # main alone, on a tree the queue's own run passed, does not
                # run the matrix again (.github/proven.py): the one place a
                # VM test result is not this run's own
                proven = '          if [ "$MAIN" = true ] && [ "$PROVEN" = true ] && [ "$VM" = skipped ]; then\n'
                self.assertEqual(text.count(proven), 1)
                self.assertIn("    if: needs.changes.outputs.proven != 'true' && needs.list.outputs.checks != '[]'\n", jobs(text)["vm"])
                # and a run whose every test passed before as this very
                # derivation (.github/vm-plan.py), the job with nothing to run
                stood = '            test "$VM" = skipped\n'
                self.assertEqual(text.count(stood), 1)
                self.assertIn('          if [ "$ran" = 0 ]; then\n' + stood, text)
                text = text.replace(stood, "")
                self.assertIn("            proven=$(python3 .github/proven.py \"$tree\" vm vm)\n", jobs(text)["changes"])
                self.assertIn('          if [ "$MAIN" = true ]; then\n', jobs(text)["changes"])
                text = text.replace(proven, "")
            text = text.lower()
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
