machine.wait_for_unit("multi-user.target")

with subtest("a box can run machines: KVM is there after boot"):
    machine.wait_until_succeeds("test -c /dev/kvm", timeout=30)

with subtest("KVM loads beside other modules, again and again"):
    vendor = machine.succeed("lsmod | grep -oE '^kvm_(amd|intel)' | head -1").strip()
    others = "btrfs xfs f2fs sctp vxlan nfsd ppdev"
    machine.succeed(
        "for i in $(seq 100); do "
        f"modprobe -ra {vendor} {others} 2>/dev/null || true; "
        f"for m in {vendor} {others}; do modprobe $m & done; wait; done",
        timeout=120,
    )
    machine.succeed(f"lsmod | grep -q '^{vendor} '")
    machine.fail("dmesg | grep -E 'kernel BUG|Oops'")
