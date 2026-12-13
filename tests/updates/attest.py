"""Test-only authority for updater fault fixtures, never production validation.
The public key is pinned only by tests/lib/enrolled.nix. Intentional bad OS
images are authorized here so updater rollback/health tests can exercise them.
"""
import base64
import hashlib
import json
import sys
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

build = json.load(open(sys.argv[1]))
policy = json.load(open(sys.argv[2]))
key = Ed25519PrivateKey.from_private_bytes(bytes([71]) * 32)

def encoded(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":")).encode()

def digest(value):
    return hashlib.sha256(encoded(value)).hexdigest()

def hashed(value):
    return hashlib.sha256(value).hexdigest()

def sign(report):
    payload = encoded(report)
    return {"payload": base64.b64encode(payload).decode(),
            "signature": base64.b64encode(key.sign(b"commonty/ci/result-approval/v1\0" + payload)).decode()}

def report(job, input_digest, artifacts, image, log):
    return {"job": job, "assignment": 1, "attempt": 1, "generation": 1, "box_epoch": 1,
            "input_digest": input_digest, "target": {"os": "Linux", "architecture": "X86_64", "image": image, "entitlements": []},
            "image": image, "engine_revision": policy["engine_revision"], "verdict": "Verified", "artifacts": artifacts, "log": log}

candidate = {"revision": build["rev"], "artifacts": {f"os/{name}": digest(system) for name, system in build["boxes"].items()}}
checks = []
for name in policy["required_checks"]:
    output = report(hashed(f"repository-ci/{name}".encode()), hashed(name.encode()),
                    digest(candidate["artifacts"]) if name == policy["artifact_check"] else "d" * 64, "e" * 64, "f" * 64)
    checks.append({"id": name, "input_digest": output["input_digest"], "approval": sign(output)})
statement = {"version": 1, "policy_digest": digest(policy), "candidate": candidate, "checks": checks}
aggregate = report(hashed(b"repository-ci/aggregate/v1"), digest(statement), digest(candidate["artifacts"]), digest(policy), digest(checks))
with open(sys.argv[3], "w") as out:
    json.dump({"statement": statement, "approval": sign(aggregate)}, out)
