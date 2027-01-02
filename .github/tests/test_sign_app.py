#!/usr/bin/env python3
"""app/sign-update.sh and app/android/sign-release.sh, run with stand-ins for GitHub, Nix and the keys:
python3 -m unittest discover -s .github/tests -p 'test_*.py'"""
import base64
import hashlib
import io
import json
import os
import pathlib
import subprocess
import tempfile
import unittest
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
# minisign says what it was asked to sign, and the APK's certificate is "cert"
NIX = r"""#!/usr/bin/env bash
if [ "$1" = build ]; then echo "$FAKE/built"; exit; fi
while [ "$1" != -c ]; do shift; done; shift
case "$1 $2" in
  "apksigner sign") while [ $# -gt 1 ]; do [ "$1" != --out ] || cp "${@: -1}" "$2"; shift; done;;
  "apksigner verify") echo "Signer #1 certificate SHA-256 digest: $(printf cert | sha256sum | cut -d' ' -f1)";;
  "openssl x509") printf cert;;
  "minisign -S") while [ $# -gt 0 ]; do case $1 in -x) x=$2;; -t) t=$2;; esac; shift; done; printf '%s' "$t" > "$x";;
esac
"""
GH = r"""#!/usr/bin/env bash
case "${@: -1}" in
  */runs\?*) cat "$FAKE/runs.json";;
  */artifacts\?*) cat "$FAKE/artifacts.json";;
  */zip) cat "$FAKE/bundle.zip";;
esac
"""


class Signing(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.at = pathlib.Path(tmp.name)
        for d in ("bin", "built", "keys", "out", "repo/app/tauri", "repo/app/android"):
            (self.at / d).mkdir(parents=True)
        for name, text in (("nix", NIX), ("gh", GH)):
            (self.at / "bin" / name).write_text(text)
            (self.at / "bin" / name).chmod(0o755)
        (self.at / "built/commonty.apk").write_bytes(b"apk")
        (self.at / "keys/app-update").write_text(base64.b64encode(b"key").decode())
        self.env = {**os.environ, "PATH": f"{self.at}/bin:{os.environ['PATH']}", "FAKE": str(self.at), "COMMONTY": "true",
                    "COMMONTY_KEYS": str(self.at / "keys"), "GIT_CONFIG_GLOBAL": "/dev/null"}

    def app(self, semver):
        """A repository whose app is `semver`, and its commit"""
        repo = self.at / "repo"
        key = base64.b64encode(b"untrusted comment: key\nRWQ=\n").decode()
        (repo / "app/tauri/tauri.conf.json").write_text(json.dumps({"version": semver, "plugins": {"updater": {"pubkey": key}}}))
        for c in (["init", "-q"], ["add", "."], ["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-qm", "app"]):
            subprocess.run(["git", "-C", repo, *c], check=True, env=self.env)
        return subprocess.run(["git", "-C", repo, "rev-parse", "HEAD"], check=True, capture_output=True, text=True).stdout.strip()

    def sign(self, script, *args, cwd="repo"):
        return subprocess.run(["bash", ROOT / script, *args], cwd=self.at / cwd, env=self.env, capture_output=True, text=True)

    def update(self, version, rev, name):
        bundle = io.BytesIO()
        with zipfile.ZipFile(bundle, "w") as z:
            z.writestr(f"deb/{name}", b"the package")
        (self.at / "bundle.zip").write_bytes(bundle.getvalue())
        (self.at / "runs.json").write_text(json.dumps({"workflow_runs": [{
            "path": ".github/workflows/package.yml", "event": "workflow_dispatch", "head_branch": "main", "display_title": "package linux-x86_64",
            "head_sha": rev, "head_repository": {"full_name": "David-Bascom05/Commonty"}, "run_number": 1, "id": 5,
            "status": "completed", "conclusion": "success"}]}))
        (self.at / "artifacts.json").write_text(json.dumps({"artifacts": [{
            "name": "app-linux-x86_64", "expired": False, "id": 6, "digest": f"sha256:{hashlib.sha256(bundle.getvalue()).hexdigest()}"}]}))
        return self.sign("app/sign-update.sh", version, rev, "linux-x86_64", f"deb/{name}", str(self.at / "out"))

    def signed(self, file):
        return base64.b64decode(file.read_text()).decode()

    def test_a_package_of_a_release_and_of_a_patch(self):
        for version, semver in (("0.15", "0.15.0"), ("0.15.3", "0.15.3")):
            rev, name = self.app(semver), f"Commonty_{semver}_amd64.deb"
            done = self.update(version, rev, name)
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertIn(f"\tfile:{name}\tversion:{semver}\trev:{rev}", self.signed(self.at / f"out/{name}.sig"))

    def test_the_commits_app_must_be_that_version(self):
        for version, semver in (("0.15", "0.15.3"), ("0.15.3", "0.15.0"), ("0.15.3", "0.15.4")):
            done = self.update(version, self.app(semver), "Commonty_x_amd64.deb")
            self.assertEqual(done.returncode, 1)
            self.assertIn(f"is {semver}, not", done.stderr)

    def test_the_apks_of_a_release_and_of_a_patch(self):
        for version, semver in (("0.15", "0.15.0"), ("0.15.3", "0.15.3")):
            rev = self.app(semver)
            done = self.sign("app/android/sign-release.sh", version, rev)
            self.assertEqual(done.returncode, 0, done.stderr)
            platforms = json.loads("{" + ",".join(done.stdout.splitlines()) + "}")
            for platform, apk in (("android-aarch64", f"commonty-{version}.apk"), ("android-armv7", f"commonty-{version}-tv32.apk")):
                self.assertEqual(platforms[platform]["url"], f"https://github.com/David-Bascom05/Commonty/releases/download/app-v{version}/{apk}")
                self.assertIn(f"\tfile:{apk}\tversion:{semver}\trev:{rev}", self.signed(self.at / "repo" / f"{apk}.sig"))

    def test_a_version_has_one_spelling(self):
        for version in ("0.15.0", "0.15.03", "0.15.", "0.15.3.1", "0.015", "1", "0.15.3-rc1"):
            for script, more in (("app/sign-update.sh", ["linux-x86_64", "deb/x"]), ("app/android/sign-release.sh", [])):
                done = self.sign(script, version, "a" * 40, *more)
                self.assertEqual((done.returncode, done.stderr), (1, "the version is 0.N, or 0.N.P for a patch\n"), f"{script} {version}")


if __name__ == "__main__":
    unittest.main()
