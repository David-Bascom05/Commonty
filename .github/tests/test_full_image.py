# .github/full-image.py: a box offers ubuntu-full only after its test passed
# on the pinned commit, in one of main's own runs
import importlib.util
import json
import os
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("full_image", os.path.join(HERE, "..", "full-image.py"))
full = importlib.util.module_from_spec(spec)
spec.loader.exec_module(full)
REV = "d" * 40


def tree(images):
    root = tempfile.TemporaryDirectory()
    os.makedirs(os.path.join(root.name, "fleet/boxes"))
    os.makedirs(os.path.join(root.name, "core/ci/images"))
    with open(os.path.join(root.name, "fleet/boxes/a.json"), "w") as f:
        json.dump({"ci": {"images": images}}, f)
    with open(os.path.join(root.name, "core/ci/images/pin.json"), "w") as f:
        json.dump({"revision": REV}, f)
    return root


def api(run=None, job="success", name=full.JOB):
    r = {"id": 1, "head_sha": REV, "path": ".github/workflows/vm.yml", "head_branch": "main", "event": "push", "display_title": "vm",
         "head_repository": {"full_name": full.REPO}, **(run or {})}

    def get(path):
        if "/jobs?" in path:
            return {"jobs": [{"name": name, "conclusion": job}]}
        return {"workflow_runs": [r]}

    return get


class FullImage(unittest.TestCase):
    def judge(self, images, get):
        with tree(images) as root:
            return full.judge(root, get)

    def test_no_box_offering_it_asks_github_nothing(self):
        self.assertIsNone(self.judge(["ubuntu-slim"], None))

    def test_passed_on_the_pinned_commit(self):
        self.assertIsNone(self.judge(["ubuntu-full"], api()))

    def test_failed_skipped_or_another_job_refuses(self):
        for get in [api(job="failure"), api(job="skipped"), api(name="vm (ci-vm-ubuntu)"),
                    api(name="vm-fast (ci-vm-ubuntu-full)")]:
            self.assertIn("has not passed", self.judge(["ubuntu-full"], get))

    def test_only_mains_own_runs_of_that_commit_count(self):
        for over in [{"head_branch": "queue/1"}, {"event": "pull_request"}, {"head_sha": "e" * 40},
                     {"display_title": "vm by hand ci-vm-ubuntu-full real"}, {"display_title": "vm by hand  fast"},
                     {"path": ".github/workflows/other.yml"}, {"head_repository": {"full_name": "x/y"}}]:
            self.assertIsNotNone(self.judge(["ubuntu-full"], api(over)), over)

    def test_the_fleet_today(self):
        self.assertEqual(full.offering(os.path.dirname(os.path.dirname(HERE))), [])


if __name__ == "__main__":
    unittest.main()
