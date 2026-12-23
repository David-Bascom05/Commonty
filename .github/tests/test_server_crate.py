# The users Worker's server (core/accounts/worker) is depended on only by what
# runs it: a change to it must rebuild no client, box or CI machine. What they
# share with it is core/accounts/wire.
import os
import tomllib
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SERVER = "core/accounts/worker"
LOCAL = "core/accounts/local"
# what runs the server: itself, commonty-users-local, and the crates whose
# binaries stand up a test fleet (nothing shipped depends on them: below)
RUNS_IT = {SERVER, LOCAL, "core/ci/public-testing", "core/network/testing"}


def manifest(path):
    with open(os.path.join(ROOT, path, "Cargo.toml"), "rb") as f:
        return tomllib.load(f)


def shipped_deps():
    """{member: the members it needs to build and run (not its tests)}"""
    workspace = manifest("")["workspace"]
    members = workspace["members"]
    shared = workspace.get("dependencies", {})
    out = {}
    for member in members:
        toml = manifest(member)
        tables = [toml.get(k, {}) for k in ("dependencies", "build-dependencies")]
        for target in toml.get("target", {}).values():
            tables += [target.get(k, {}) for k in ("dependencies", "build-dependencies")]
        deps = set()
        for table in tables:
            for name, spec in table.items():
                if not isinstance(spec, dict):
                    continue
                if "path" in spec:
                    deps.add(os.path.normpath(os.path.join(member, spec["path"])))
                elif spec.get("workspace") and "path" in shared.get(name, {}):
                    deps.add(os.path.normpath(shared[name]["path"]))
        out[member] = deps & set(members)
    return out


def reaches(deps, start, ends):
    """the path from start to the first of ends, or None"""
    seen, todo = set(), [[start]]
    while todo:
        path = todo.pop()
        for d in deps[path[-1]]:
            if d in ends:
                return path + [d]
            if d not in seen:
                seen.add(d)
                todo.append(path + [d])
    return None


class ServerCrate(unittest.TestCase):
    def test_no_shipped_crate_depends_on_the_server(self):
        deps = shipped_deps()
        self.assertIn(SERVER, deps)
        bad = [" -> ".join(p) for m in sorted(deps) if m not in RUNS_IT
               for p in [reaches(deps, m, {SERVER, LOCAL})] if p]
        self.assertEqual(bad, [], "share it through core/accounts/wire instead")

    def test_nothing_shipped_depends_on_what_runs_it(self):
        deps = shipped_deps()
        testing = RUNS_IT - {SERVER}
        bad = [f"{m} -> {d}" for m in sorted(deps) if m not in RUNS_IT for d in sorted(deps[m] & testing)]
        self.assertEqual(bad, [])

    def test_a_dependency_is_seen_through_others(self):
        deps = {"a": {"b"}, "b": {SERVER}, SERVER: set()}
        self.assertEqual(reaches(deps, "a", {SERVER}), ["a", "b", SERVER])
        self.assertIsNone(reaches({"a": set()}, "a", {SERVER}))


if __name__ == "__main__":
    unittest.main()
