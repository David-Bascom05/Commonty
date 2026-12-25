UNIT = f"commonty-computer-{ID}.service"


def compute(line):
    box.succeed(
        "mkdir -p /run/systemd/system/commonty-compute.service.d",
        f"printf '[Service]\\n{line}' > /run/systemd/system/commonty-compute.service.d/release.conf",
        "systemctl daemon-reload",
        "systemctl restart commonty-compute.service",
    )
    box.wait_until_succeeds("test -S /run/commonty-compute/orders.sock")


def of_unit(what, unit=UNIT):
    return box.succeed(f"systemctl show -P {what} {unit}").strip()


# the released one's service, on the new one's box
compute(f"ExecStart=\\nExecStart={OLD} serve {CONF}\\n")
assert OLD in of_unit("ExecStart", "commonty-compute.service")
