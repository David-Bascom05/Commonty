import json
import os


def run_parts(parts):
    """the test's independent cases: all, or the one this machine is for
    (`passthru.parts`, .github/vm-plan.py)"""
    assert list(parts) == json.loads(str(nix["parts"])), "the test's .nix lists other parts"
    for name in [os.environ["PART"]] if os.environ.get("PART") else parts:
        parts[name]()


