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
# by the image's label: the box runs its current image for it
box.succeed("commonty-ci-fixture private-send /tmp/private /tmp/source nixos")
# nothing the app wrote is plain: the workflow's words are in no stored byte
box.fail("grep -r -q 'actual isolated job' /tmp/private/store")
# the box's agent, under the limits its unit has (os/services/control): the
# store belongs to another user, as storage's does, so only the capabilities
# the unit grants reach it (PrivateTmp is left out: the store is under /tmp)
box.succeed("chown -R nobody:nogroup /tmp/private/store && chmod -R go-rwx /tmp/private/store")
agent = ("systemd-run --pipe --wait --collect --quiet"
         " -p ProtectSystem=strict -p ProtectHome=yes -p PrivateDevices=yes -p NoNewPrivileges=yes"
         " -p ProtectKernelTunables=yes -p ProtectKernelModules=yes -p ProtectControlGroups=yes"
         " -p RestrictNamespaces=yes -p LockPersonality=yes -p MemoryDenyWriteExecute=yes"
         " -p 'RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX' -p UMask=0077"
         " -p 'ReadWritePaths=/tmp/private/store /data/ci /var/lib/commonty-ci-private /run/commonty-ci'"
         " -p 'CapabilityBoundingSet=CAP_DAC_OVERRIDE CAP_CHOWN' -p 'AmbientCapabilities=CAP_DAC_OVERRIDE CAP_CHOWN'"
         " commonty-control-agent private-run /tmp/private/notice.json /tmp/private/store")
box.succeed("timeout 900 " + agent + " > /tmp/private/report.json")
box.succeed("jq -e '.state == \"candidate\"' /tmp/private/report.json")
# the owner's app opens them
ran = box.succeed("commonty-ci-fixture private-check /tmp/private").strip()
# the output names the exact image the label stood for
assert ran == "ran on " + image_hash, ran
# the same notice again changes nothing: its permits were taken once
box.fail("timeout 120 " + agent)
