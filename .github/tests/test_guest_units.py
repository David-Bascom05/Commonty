"""The full Ubuntu image starts the job however the executor hands it over:
its guest unit's conditions name both engines' request (no VM test short of an
hour would tell)."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


class GuestUnit(unittest.TestCase):
    def test_either_engines_request_starts_it(self):
        serial = re.search(r'REQUEST_SERIAL: &str = "([^"]+)"', (ROOT / "core/ci/executor/src/vm.rs").read_text())[1]
        script = (ROOT / "core/ci/images/ubuntu-full/commonty.sh").read_text()
        unit = script.split("commonty-ci-guest.service <<EOF\n")[1].split("\nEOF")[0]
        conditions = [line.split("=", 1)[1] for line in unit.splitlines() if line.startswith("Condition")]
        # each with a "|": any one of them is enough
        self.assertEqual(conditions, [f"|/dev/disk/by-id/virtio-{serial}",
                                      "|/sys/firmware/qemu_fw_cfg/by_name/opt/commonty/ci-request/raw"])


if __name__ == "__main__":
    unittest.main()
