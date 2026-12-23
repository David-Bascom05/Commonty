import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
import stop  # noqa: E402


def job(name, status="in_progress", conclusion=None, runner="r1"):
    return {"name": name, "status": status, "conclusion": conclusion, "runner_name": runner, "steps": []}


class Stop(unittest.TestCase):
    def setUp(self):
        os.environ.update(GITHUB_REPOSITORY="o/r", GITHUB_RUN_ID="7", GITHUB_RUN_ATTEMPT="2")

    def run_over(self, *answers):
        answers, calls, slept = list(answers), [], []

        def call(path, method="GET"):
            calls.append((method, path))
            return {"jobs": answers.pop(0)} if method == "GET" else {}

        self.assertEqual(stop.main(call, slept.append), 0)
        return [p for m, p in calls if m == "POST"], len(slept)

    def test_a_failed_job_cancels_the_run(self):
        running = [job("linux"), job("platforms (macos-latest)")]
        failed = [job("linux", "completed", "failure"), job("platforms (macos-latest)")]
        self.assertEqual(self.run_over(running, failed), (["repos/o/r/actions/runs/7/cancel"], 1))

    def test_a_green_run_is_left_alone(self):
        done = [job("linux", "completed", "success"), job("android", "completed", "skipped")]
        self.assertEqual(self.run_over(done, done + [job("app-required")]), ([], 1))

    def test_what_does_not_fail_the_run_does_not_stop_it(self):
        jobs = [job("caches (linux)", "completed", "failure"),
                job("platforms (windows-latest)", "completed", "failure", runner="")]
        self.assertIsNone(stop.look(jobs))


if __name__ == "__main__":
    unittest.main()
