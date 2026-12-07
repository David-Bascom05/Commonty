box.start()
box.wait_for_unit("multi-user.target")
box.succeed("test -c /dev/kvm")
box.wait_for_unit("commonty-ci-transport.service")
box.succeed("mkdir -p /tmp/private /tmp/source/.commonty/workflows")
workflow = """name: isolation
on: push
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - run: |
          test ! -e /data/ci
          printf 'actual isolated job\\n' > artifact.txt
      - uses: actions/upload-artifact@0000000000000000000000000000000000000000
        with:
          name: proof
          path: artifact.txt
"""
box.succeed("printf %s " + __import__('shlex').quote(workflow) + " > /tmp/source/.commonty/workflows/check.yml")
box.succeed("git -C /tmp/source init -b main && git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid add . && git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid commit -m fixture")
image_hash = box.succeed("cat " + nix["imageHashFile"]).strip()
# the owner's app: sealed deliveries and source into the owner's space
box.succeed("commonty-ci-fixture private-send /tmp/private /tmp/source " + image_hash)
# nothing the app wrote is plain: the workflow's words are in no stored byte
box.fail("grep -r -q 'actual isolated job' /tmp/private/store")
# the box's agent: from the store, through the executor, results back
box.succeed("timeout 900 commonty-control-agent private-run /tmp/private/notice.json /tmp/private/store > /tmp/private/report.json")
box.succeed("jq -e '.state == \"candidate\"' /tmp/private/report.json")
# the owner's app opens them
box.succeed("commonty-ci-fixture private-check /tmp/private")
# the same notice again changes nothing: its permits were taken once
box.fail("timeout 120 commonty-control-agent private-run /tmp/private/notice.json /tmp/private/store")
