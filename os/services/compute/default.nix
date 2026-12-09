# Remote computers and hosting on a box (docs/design/compute.md): the range
# of users each hosted VM's QEMU runs as (one per computer, never shared),
# whose sockets carry its traffic (QEMU's user-mode network, the way to the
# box's loopback through 10.0.2.2 included), and the egress firewall on
# those users: the open
# internet only, never the box, its home's networks (whatever addresses
# they use: kept in sync with the box's on-link routes), port 25 or mining
# pools.
{ config, lib, pkgs, ... }:
let
  cfg = config.commonty.compute;
  box = lib.getExe cfg.package;
in
{
  options.commonty.compute = {
    enable = lib.mkEnableOption "remote computers and hosting";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/compute/package.nix { };
    };
    uids = lib.mkOption {
      type = lib.types.str;
      default = "62500-63499";
      description = "The users hosted VMs run as, one per computer; the egress firewall matches their sockets.";
    };
  };
  config = lib.mkIf cfg.enable {
    # a VM's vsock reaches only its own daemon's sockets (vhost-device-vsock):
    # the box offers nothing on the host-wide vsock, not even systemd's sshd
    boot.kernelParams = [ "systemd.ssh_auto=no" ];
    systemd.units."sshd-vsock.socket".enable = false;
    boot.blacklistedKernelModules = [ "vhost_vsock" ];
    networking.nftables.enable = true;
    environment.systemPackages = [ cfg.package ];
    systemd.services.commonty-compute-firewall = {
      description = "The hosted VMs' egress rules";
      wantedBy = [ "multi-user.target" ];
      after = [ "nftables.service" "network-online.target" ];
      wants = [ "network-online.target" ];
      path = [ pkgs.iproute2 pkgs.nftables ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      script = ''
        nft delete table inet commonty-compute 2>/dev/null || true
        ${box} firewall --uids ${cfg.uids} | nft -f -
        ${box} lan | nft -f -
      '';
    };
    # the home's networks follow the box's routes: a new DHCP lease or IPv6
    # prefix is in the set within seconds
    systemd.services.commonty-compute-lan = {
      description = "The home's networks, kept in the egress rules";
      wantedBy = [ "multi-user.target" ];
      after = [ "commonty-compute-firewall.service" ];
      requires = [ "commonty-compute-firewall.service" ];
      path = [ pkgs.iproute2 pkgs.nftables pkgs.coreutils ];
      serviceConfig.Restart = "always";
      script = ''
        ${box} lan | nft -f -
        ip monitor route | while read -r _; do
          ${box} lan | nft -f -
        done
      '';
    };
  };
}
