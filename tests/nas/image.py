machine.wait_for_unit("docker.service")
machine.succeed(f"docker load < {nix['image']}")
# reached as a NAS reaches a relay: out of its own network
at = machine.succeed("ip -4 -o addr show eth1 | awk '{print $4}' | cut -d/ -f1").strip()
print(machine.succeed(
    f"COMMONTY_TRY_AT={at} timeout 200 {nix['tests']}/nas_image --ignored --nocapture 2>&1"
))
assert not machine.succeed("docker ps -aq").strip()
