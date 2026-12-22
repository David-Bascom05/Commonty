# Remote computers and hosting on a box (docs/design/compute.md): the range
# of users each hosted VM's QEMU runs as (one per computer, never shared),
# whose sockets carry its traffic (QEMU's user-mode network, the way to the
# box's loopback through 10.0.2.2 included), and the egress firewall on
# those users: the open
# internet only, never the box, its home's networks (whatever addresses
# they use: kept in sync with the box's on-link routes), port 25 or mining
# pools.
#
# The computers themselves: `commonty-compute-box serve` takes the
# controller's signed orders (core/compute/box/src/order.rs) on a socket only
# root reaches, and makes, starts, stops, saves, resizes, rebuilds and trashes
# each computer's VM.
{ config, lib, pkgs, options, ... }:
let
  # the private network service is the storage box service's
  storage = options ? commonty && options.commonty ? storage;
  cfg = config.commonty.compute;
  box = lib.getExe cfg.package;
  fleet = config.commonty.fleet or { };
  control = config.commonty.control or { };
  range = map lib.toInt (lib.splitString "-" cfg.uids);
  pinned = {
    fleet = fleet.usersOwner or null;
    controller_key = fleet.controlKey or null;
    controller_epoch = fleet.controlEpoch or 1;
    box_id = control.boxId or null;
  } // cfg.pins;
  # orders come only from a controller the box knows: without one, no
  # computers (the egress rules still load)
  ordered = lib.all (v: v != null) (lib.attrValues pinned);
  settings = pkgs.writeText "commonty-compute.json" (builtins.toJSON (pinned // {
    uids = range;
    state = "/var/lib/commonty-compute";
    run = "/run/commonty-compute";
    qemu = lib.getExe' pkgs.qemu_kvm "qemu-system-${pkgs.stdenv.hostPlatform.qemuArch}";
    qemu_img = lib.getExe' pkgs.qemu_kvm "qemu-img";
    images = cfg.images;
    nested = cfg.nested;
    attach = cfg.attach;
    systemd_run = lib.getExe' config.systemd.package "systemd-run";
    systemctl = lib.getExe' config.systemd.package "systemctl";
    mkfs_fat = lib.getExe' pkgs.dosfstools "mkfs.fat";
    mcopy = lib.getExe' pkgs.mtools "mcopy";
    cpu_millis = cfg.capacity.cpuMillis;
    memory = cfg.capacity.memory;
    orders_gid = ordersGid;
    now_gid = if storage then nowGid else null;
    # Linux computers on Cloud Hypervisor where their image boots there and
    # their disks' directory is on ZFS (docs/design/compute.md, VM engines)
    cloud_hypervisor = {
      binary = lib.getExe' pkgs.cloud-hypervisor "cloud-hypervisor";
      firmware = "${pkgs.OVMF-cloud-hypervisor.fd}/FV/CLOUDHV.fd";
      passt = lib.getExe' pkgs.passt "passt";
      ip = lib.getExe' pkgs.iproute2 "ip";
      zfs = lib.getExe' config.boot.zfs.package "zfs";
    };
    engines = cfg.engines;
  }));
  # the control agent's way to the orders socket: its own group, never the
  # one the private network's attach socket admits
  ordersGid = builtins.elemAt range 0 - 1;
  # the network service's way to now.sock, wake.sock and game.sock: what a
  # computer is doing, for its owner's devices only (commonty-storage-net
  # compute_now.rs); a game server woken, and asked by those on its network
  # (game.rs)
  nowGid = builtins.elemAt range 0 - 2;
in
{
  imports = [ ./images.nix ];
  options.commonty.compute = {
    enable = lib.mkEnableOption "remote computers and hosting";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/compute/package.nix { };
    };
    uids = lib.mkOption {
      type = lib.types.str;
      default = "62500-62563";
      description = "The users hosted VMs run as, one per computer (so at most this many computers on the box); the egress firewall matches their sockets.";
    };
    pins = lib.mkOption {
      type = lib.types.attrs;
      default = { };
      description = "Overrides of what orders are trusted from (fleet, controller_key, controller_epoch, box_id); by default the fleet's and the control agent's.";
    };
    images = lib.mkOption {
      type = lib.types.str;
      default = cfg.imageBuild.dir;
      description = "Where the OS images offered are, one <os>.qcow2 each: the box builds them (images.nix).";
    };
    engines = lib.mkOption {
      type = lib.types.submodule {
        options.linux = lib.mkOption { type = lib.types.enum [ "qemu" "cloud-hypervisor" ]; default = "cloud-hypervisor"; };
        # no Windows computers yet; kept as CI's
        options.windows = lib.mkOption { type = lib.types.enum [ "qemu" "cloud-hypervisor" ]; default = "qemu"; };
      };
      default = { };
      description = "The VM engine new computers get, where their image boots on it; QEMU otherwise. A computer keeps the engine it was made for.";
    };
    nested = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "The box offers nested virtualisation to computers that ask for it.";
    };
    attach = lib.mkOption {
      type = lib.types.str;
      default = if storage && config.commonty.storage.networkAttach != null then config.commonty.storage.networkAttach else "/run/commonty-network/attach.sock";
      description = "The private network service's attach socket, where each computer gets its NIC on its owner's networks.";
    };
    capacity = {
      cpuMillis = lib.mkOption {
        type = lib.types.ints.positive;
        default = 1000;
        description = "Cores (in thousandths) computers may use at once on this box.";
      };
      memory = lib.mkOption {
        type = lib.types.ints.positive;
        default = 2 * 1024 * 1024 * 1024;
        description = "Memory in bytes computers (QEMU's own included) may use at once on this box.";
      };
    };
  };
  config = lib.mkIf cfg.enable (lib.mkMerge [ {
    # each computer's user and group, named so systemd can run its units as them
    users.users = lib.listToAttrs (map (u: lib.nameValuePair "commonty-vm-${toString u}" {
      uid = u;
      group = "commonty-vm-${toString u}";
      isSystemUser = true;
    }) (lib.range (builtins.elemAt range 0) (builtins.elemAt range 1)));
    # and this service's own group, the only one the attach socket admits
    users.groups = lib.listToAttrs (map (u: lib.nameValuePair "commonty-vm-${toString u}" { gid = u; })
      (lib.range (builtins.elemAt range 0) (builtins.elemAt range 1))) // {
        commonty-compute = { };
        commonty-compute-orders.gid = ordersGid;
        commonty-compute-now.gid = nowGid;
      };
    environment.etc."commonty-compute/config.json" = lib.mkIf ordered { source = settings; };
    systemd.services.commonty-compute = lib.mkIf ordered {
      description = "Remote computers: the controller's orders";
      wantedBy = [ "multi-user.target" ];
      after = [ "commonty-compute-lan.service" ];
      requires = [ "commonty-compute-firewall.service" ];
      serviceConfig = {
        ExecStart = "${box} serve /etc/commonty-compute/config.json";
        StateDirectory = "commonty-compute";
        StateDirectoryMode = "0711";
        RuntimeDirectory = "commonty-compute";
        RuntimeDirectoryMode = "0711";
        RuntimeDirectoryPreserve = "yes";
        # the computers' units are systemd's, not this one's: they outlive a
        # restart of it, and stop with the box
        KillMode = "process";
        Restart = "always";
        UMask = "0077";
        SupplementaryGroups = [ "commonty-compute" ];
      };
    };
    # a computer is reached over its owner's private network, never vsock:
    # the box offers nothing on the host-wide vsock, not even systemd's sshd
    # (Cloud Hypervisor's vsock is each VM's own Unix socket, for its guest
    # agent and game channel: David's decision, 2026-12-22)
    boot.kernelParams = [ "systemd.ssh_auto=no" ];
    systemd.units."sshd-vsock.socket".enable = lib.mkForce false;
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
  } (lib.optionalAttrs (options ? commonty.control.capabilities) {
    # in the release-signed descriptor: the controller places computers only
    # where the release says the box hosts them, and what it gives them
    commonty.control.capabilities = [
      "compute"
      "compute-cpu:${toString cfg.capacity.cpuMillis}"
      "compute-memory:${toString (cfg.capacity.memory / (1024 * 1024))}"
    ];
  }) (lib.optionalAttrs storage {
    commonty.storage.networkAttachGroup = lib.mkDefault "commonty-compute";
    commonty.storage.computeNow = lib.mkIf ordered "/run/commonty-compute/now.sock";
    # game servers: woken by the network, reached by the app (games.rs)
    commonty.storage.computeWake = lib.mkIf ordered "/run/commonty-compute/wake.sock";
    commonty.storage.computeGame = lib.mkIf ordered "/run/commonty-compute/game.sock";
    systemd.services.commonty-storage.serviceConfig.SupplementaryGroups = lib.mkIf ordered [ "commonty-compute-now" ];
  }) ]);
}
