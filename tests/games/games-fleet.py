box.wait_for_unit("multi-user.target")
out = box.succeed("timeout 420 fleet_e2e 2>&1")
print(out)
assert "fleet_e2e: ok" in out, out
