machine.wait_for_unit("multi-user.target")
for u in ("retention", "way-out", "home"):
    machine.wait_for_unit(f"commonty-{u}.service")

STORE, WAY, HOME = "/run/commonty-retention/store.sock", "/run/commonty-way-out/sock", "/run/commonty-home/sock"


def inside(unit, *sockets):
    return machine.succeed(f"{nix['inside']} commonty-{unit} {' '.join(sockets)}").split()


# as the storage service, which does not run here: its user and its groups
def storage(socket):
    groups = machine.succeed("systemctl show -P SupplementaryGroups commonty-storage").strip()
    machine.succeed(
        f"systemd-run --wait --pipe -p User=commonty-storage -p Group=commonty-storage -p 'SupplementaryGroups={groups}' "
        f"{nix['connect']} {socket}"
    )


def held():
    for s in (STORE, WAY, HOME):
        machine.wait_for_file(s)
        storage(s)
    # neither reaches the storage authority, which asks nobody who they are, nor the other
    got = {u: inside(u, STORE, other) for u, other in (("way-out", HOME), ("home", WAY))}
    print(got)
    assert got == {"way-out": ["EACCES"] * 2, "home": ["EACCES"] * 2}, got


held()
# its folder is made anew: what was hidden in a unit's own view is seen again
machine.succeed("systemctl restart commonty-retention.service")
held()

print(machine.succeed(f"{nix['look']} 2>&1"))
print(machine.succeed(f"{nix['full']} 2048 2>&1"))
print(machine.succeed("systemd-analyze security commonty-way-out.service --no-pager | tail -1"))
