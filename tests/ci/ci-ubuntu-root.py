import json, shlex
guest.start()
guest.wait_for_unit("ubuntu-root.service")
tools = json.loads(guest.succeed("cat /etc/commonty-ci/guest.json"))
guest.succeed("grep -qx 'ID=ubuntu' /ubuntu/etc/os-release")
guest.succeed("mkdir -p /var/lib/commonty-ci/artifacts")
workflow = """name: ubuntu
on: push
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - run: |
          grep -qx 'ID=ubuntu' /etc/os-release
          node --version
          gh --version
          pwsh -NoProfile -Command 'Write-Output ok'
          aws --version
          az version
          gcloud --version
          sudo -u runner sudo -n true
          test -x "$ANDROID_NDK_LATEST_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android28-clang"
          nix eval --expr '1 + 1'
"""
guest.succeed("mkdir -p /var/lib/commonty-ci/workspace/.github/workflows && cd /var/lib/commonty-ci/workspace && git init -q -b main")
guest.succeed("printf %s " + shlex.quote(workflow) + " > /var/lib/commonty-ci/workspace/.github/workflows/ci.yml")
guest.succeed("cd /var/lib/commonty-ci/workspace && git add . && git -c user.name=t -c user.email=t@example.invalid commit -qm t")
engine = tools["engine"]
given = "".join(f" {k}={shlex.quote(v)}" for k, v in tools["env"].items())
env = "env -i" + given + " PATH=" + shlex.quote(tools["path"]) + " HOME=/var/lib/commonty-ci/workspace/.ci-home CI=true WRKFLW_FRESH_WORKSPACE=1"
print(guest.succeed("cd /var/lib/commonty-ci/workspace && " + env + " " + engine + " --format json plan --runtime emulation --job test --event push --branch main .github/workflows/ci.yml 2>&1"))
run = guest.succeed("cd /var/lib/commonty-ci/workspace && " + env + " " + engine + " --format json run --runtime emulation --fresh-workspace --job test --no-record --event push --branch main .github/workflows/ci.yml 2>&1")
print(run[-6000:])
assert '"verdict":"verified"' in run, "the job did not pass in the Ubuntu root"
