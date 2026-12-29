machine.wait_for_unit("multi-user.target")
machine.wait_for_unit("commonty-way-out.service")
print(machine.succeed(f"{nix['look']} 2>&1"))
print(machine.succeed("systemd-analyze security commonty-way-out.service --no-pager | tail -1"))
