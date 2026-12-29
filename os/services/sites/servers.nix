# The servers of members' sites (docs/design/sites.md, A site with a server):
# each in a VM of its own, started by a program of its own when the sites
# program asks on a local socket, and gone when that connection is. Neither
# that program nor the VM is root's or has a network. Off, and the sites
# program does not ask yet.
{
  config,
  lib,
  pkgs,
  inputs,
  ...
}:
let
  cfg = config.commonty.sites.servers;
  name = "commonty-site-servers";
  within = "/run/${name}";
  kept = "/var/lib/${name}";
  file = pkgs.writeText "${name}.json" (
    builtins.toJSON {
      hypervisor = lib.getExe' pkgs.cloud-hypervisor "cloud-hypervisor";
      firmware = "${pkgs.OVMF-cloud-hypervisor.fd}/FV/CLOUDHV.fd";
      image = "${cfg.image}/commonty-site-guest.raw";
      inherit within;
      group = cfg.gid;
      disks = kept;
      inherit (cfg) cpus;
      memory_mib = cfg.memoryMiB;
      arrives_ms = 60000;
      boots_ms = 60000;
    }
  );
in
{
  options.commonty.sites.servers = {
    enable = lib.mkEnableOption "running the servers of members' sites";
    image = lib.mkOption {
      type = lib.types.package;
      default = import ../../../core/sites/image.nix { inherit pkgs inputs; };
      defaultText = lib.literalExpression "core/sites/image.nix";
      description = "The disk every server's VM boots from.";
    };
    socket = lib.mkOption {
      type = lib.types.str;
      default = "/run/commonty-site-server.sock";
      readOnly = true;
      description = "Where the sites program asks for one.";
    };
    atOnce = lib.mkOption {
      type = lib.types.ints.positive;
      default = 16;
      description = "The most that run at once (core/sites/box/src/awake.rs keeps to it too).";
    };
    cpus = lib.mkOption {
      type = lib.types.ints.positive;
      default = 1;
    };
    memoryMiB = lib.mkOption {
      type = lib.types.ints.between 256 16384;
      default = 512;
    };
    gid = lib.mkOption {
      type = lib.types.ints.between 1 65535;
      default = 62405;
      description = "The group that may connect to a server: its VMs' own and the sites program.";
    };
  };

  config = lib.mkIf cfg.enable {
    users.users.${name} = {
      isSystemUser = true;
      group = name;
    };
    users.groups.${name}.gid = cfg.gid;
    # it connects to the VMs, and makes nothing in their folders
    users.users.commonty-sites.extraGroups = [ name ];
    systemd.tmpfiles.rules = [
      "d ${within} 0750 ${name} ${name} -"
      # an archive waits here until its VM has it open: one left by a box that
      # stopped in between is of no use to anybody
      "D! ${kept} 0700 ${name} ${name} -"
    ];
    systemd.sockets.commonty-site-server = {
      description = "Asks for a site's server";
      wantedBy = [ "sockets.target" ];
      listenStreams = [ cfg.socket ];
      socketConfig = {
        Accept = true;
        SocketUser = "commonty-sites";
        SocketMode = "0600";
        MaxConnections = cfg.atOnce;
        # a busy box starts them one after the other; none is refused for long
        TriggerLimitIntervalSec = 0;
      };
    };
    systemd.services."commonty-site-server@" = {
      description = "A site's server, in a VM of its own";
      # nothing to look at later, and the next has its place
      unitConfig.CollectMode = "inactive-or-failed";
      serviceConfig = {
        ExecStart = "${config.commonty.sites.package}/bin/commonty-site-server ${file}";
        StandardInput = "socket";
        StandardOutput = "journal";
        StandardError = "journal";
        User = name;
        Group = name;
        SupplementaryGroups = [ "kvm" ];
        TimeoutStopSec = 10;
        ProtectSystem = "strict";
        ReadWritePaths = [
          within
          kept
        ];
        ProtectHome = true;
        InaccessiblePaths = [
          "-/data"
          "-${cfg.socket}"
          "-/run/commonty-sites"
          "-/run/commonty-feed"
          "-/run/secrets"
          "-/run/secrets.d"
        ];
        # the VM's memory and what the hypervisor needs beside it
        MemoryMax = "${toString (cfg.memoryMiB + 256)}M";
        MemorySwapMax = 0;
        CPUQuota = "${toString (cfg.cpus * 100)}%";
        # a box's storage and its owner's work come first
        CPUWeight = 20;
        IOWeight = 20;
        OOMScoreAdjust = 500;
        TasksMax = 64;
        LimitNOFILE = 1024;
        # no network at all, the box's own services neither
        PrivateNetwork = true;
        RestrictAddressFamilies = [ "AF_UNIX" ];
        DevicePolicy = "closed";
        DeviceAllow = [ "/dev/kvm rw" ];
        PrivateUsers = true;
        PrivateTmp = true;
        PrivateIPC = true;
        ProtectProc = "invisible";
        NoNewPrivileges = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        ProtectClock = true;
        ProtectHostname = true;
        RestrictNamespaces = true;
        RestrictRealtime = true;
        RestrictSUIDSGID = false; # its folders give what is made in them their group
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        SystemCallArchitectures = "native";
        CapabilityBoundingSet = "";
      };
    };
  };
}
