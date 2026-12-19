# A box as a systemd-nspawn container on the test's host instead of a VM:
# the VMs it starts (CI jobs, members' computers) then run on the host's own
# KVM, two levels deep on GitHub's runners instead of three
# (docs/design/repository-ci.md, VM tests). The host's kernel is the box's:
# its KVM, its ZFS module (the spool, tests/ci/zfs-spool.nix) and its
# nftables. The driver runs as root outside the Nix sandbox (vm.yml), so
# nspawn mounts its own /proc and /sys and registers with machined, which
# delegates the container's cgroup (the jobs' MemoryMax and CPUQuota).
{ config, lib, ... }:
{
  virtualisation.systemd-nspawn.options = lib.mkForce [
    "--private-network"
    "--machine=${config.system.name}"
    "--bind-ro=/nix/store:/nix/store"
    "--notify-ready=yes"
    "--bind=/dev/kvm"
    "--bind=/dev/net/tun"
    "--bind=/dev/zfs"
    # libzfs reads the module's version and parameters
    "--bind-ro=/sys/module"
    # a pool's file vdev, at a path the host's kernel opens too
    "--bind=/var/lib/commonty-test-zfs"
  ];
}
