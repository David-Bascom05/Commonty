#!/usr/bin/env python3
# A service takes limited keys only with a conformance test in the tree
# (docs/design/limited-keys.md, Adding a service).
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SERVICES = ROOT / "core/accounts/limited/src/services.rs"


def served(text):
    """The type names of the `service!` blocks that say `served true`."""
    found = re.findall(r'^\s*(\w+) = "[\w-]+", thing .*?\n\s*places \[[^\]]*\], served (true|false),', text, re.M)
    return [name for name, yes in found if yes == "true"], [name for name, _ in found]


class Served(unittest.TestCase):
    def test_every_service_is_read(self):
        text = SERVICES.read_text()
        _, every = served(text)
        self.assertEqual(len(every), len(re.findall(r"^service! \{", text, re.M)))

    def test_a_served_service_has_a_conformance_test(self):
        sources = [p.read_text() for d in ("core", "app") for p in (ROOT / d).rglob("*.rs")]
        for name in served(SERVICES.read_text())[0]:
            call = f"conformance::<{name}>("
            self.assertTrue(any(call in s for s in sources), f"{name} is served: a test must call {call}..)")


if __name__ == "__main__":
    unittest.main()
