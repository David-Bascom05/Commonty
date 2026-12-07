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
"""
guest.succeed("mkdir -p /work/w/.github/workflows && cd /work/w && git init -q -b main")
guest.succeed("printf %s " + shlex.quote(workflow) + " > /work/w/.github/workflows/ci.yml")
engine = tools["engine"]
env = "env -i PATH=" + shlex.quote(tools["path"]) + " HOME=/work/home CI=true WRKFLW_FRESH_WORKSPACE=1"
print(guest.succeed("cd /work/w && " + env + " " + engine + " --format json plan --runtime emulation --job test --event push --branch main .github/workflows/ci.yml 2>&1"))
print(guest.succeed("cd /work/w && " + env + " " + engine + " --format json run --runtime emulation --fresh-workspace --job test --no-record --event push --branch main .github/workflows/ci.yml 2>&1 | tail -c 6000"))
