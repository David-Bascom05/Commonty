machine.wait_for_unit("multi-user.target")
print(machine.succeed(f"unshare -nm {nix['look']} 2>&1"))
