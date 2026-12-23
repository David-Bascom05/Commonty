#!/usr/bin/env python3
"""A VM test left out (vm-plan.py) is neither a failure nor a test GitHub gave
no machine: the queue neither takes the pull request out nor asks again.
Run: python3 -m unittest discover -s .github/tests -p 'test_*.py'"""
import importlib.util
import pathlib
import unittest

HERE = pathlib.Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("merge_queue", HERE / "queue.py")
queue = importlib.util.module_from_spec(spec)
spec.loader.exec_module(queue)


def job(name, conclusion, ran=True):
    return {"name": name, "conclusion": conclusion, "runner_name": "r" if ran else "",
            "steps": [{"started_at": "2026-01-01T00:00:00Z"}] if ran else []}


class LeftOut(unittest.TestCase):
    # what a run shows when every test of a matrix is left out: the job
    # skipped, its name never expanded, no machine
    SKIPPED = [job("vm (${{ matrix.check }})", "skipped", ran=False), job("vm-required", "success")]

    def test_it_is_no_failure(self):
        self.assertFalse(any(queue.broken("vm.yml", j) for j in self.SKIPPED))

    def test_it_is_not_a_job_given_no_machine(self):
        self.assertEqual(queue.classify(self.SKIPPED, "vm-required"), ("clean", []))

    def test_beside_a_real_loss_only_the_real_one_is_asked_for_again(self):
        jobs = [*self.SKIPPED[:1], job("vm (install-sha1)", "cancelled", ran=False), job("vm-required", "failure")]
        self.assertEqual(queue.classify(jobs, "vm-required"), ("no machine", ["vm (install-sha1)"]))
        self.assertFalse(any(queue.broken("vm.yml", j) for j in jobs))


if __name__ == "__main__":
    unittest.main()
