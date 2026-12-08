# Remote computers and hosting on a box (docs/design/compute.md): the
# service's user, whose sockets carry every hosted VM's traffic (QEMU's
# user-mode network), and the egress firewall on that user: the open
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
    uid = lib.mkOption {
      type = lib.types.ints.between 1 65535;
      default = 62402;
      description = "The compute service's user: the egress firewall matches its sockets.";
    };
  };
  config = lib.mkIf cfg.enable {
    users.groups.commonty-compute = { };
    users.users.commonty-compute = {
      uid = cfg.uid;
      isSystemUser = true;
      group = "commonty-compute";
      extraGroups = [ "kvm" ];
    };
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
        ${box} firewall --uid ${toString cfg.uid} | nft -f -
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
