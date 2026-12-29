# The servers of members' sites (docs/design/sites.md, A site with a server):
# each in a VM of its own, started by a program of its own when the sites
# program asks on a local socket, and gone when that connection is. Each is run
# by a user of its own that is made for it and gone with it; neither that
# program nor the VM is root's or has a network. Off.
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
  starters = "commonty-site-starters";
  # each one's own (PrivateTmp), on the disk
  kept = "/var/tmp";
  file = pkgs.writeText "${name}.json" (
    builtins.toJSON {
      hypervisor = lib.getExe' pkgs.cloud-hypervisor "cloud-hypervisor";
      guest = cfg.guest;
      inherit within;
      disks = kept;
      inherit (cfg) cpus;
      memory_mib = cfg.memoryMiB;
      spare_mib = 1024;
      arrives_ms = 60000;
      boots_ms = 60000;
    }
  );
  # What somebody who broke out of a VM left under another deployment's id: its
  # starter could not take it away, and that server would not start. A folder
  # whose user runs nothing is nobody's. One at a time, so that none is a new
  # starter's by the time it goes
  clear = pkgs.writeShellScript "site-servers-clear" ''
    export PATH=${
      lib.makeBinPath [
        pkgs.coreutils
        pkgs.findutils
        pkgs.procps
        pkgs.util-linux
      ]
    }
    within=''${1:-${within}}
    exec 9< "$within" && flock -w 5 9 || exit 0
    find "$within" -mindepth 1 -maxdepth 1 -printf '%U %f\0' | while IFS=' ' read -r -d "" user name; do
      pgrep -U "$user" > /dev/null
      # 1: none; more: it could not be told
      [ $? = 1 ] && find "$within/$name" -maxdepth 0 -user "$user" -exec rm -rf -- {} +
    done
    exit 0
  '';
  # the most one may take: the VM's memory and what the hypervisor needs beside it
  eachMiB = cfg.memoryMiB + 256;
  # what all may take together, in hundredths of the box's memory
  share = 25;
  numbers = map toString (lib.range 1 (2 * cfg.atOnce));
  eachPlace =
    make: lib.listToAttrs (map (n: lib.nameValuePair "commonty-site-server-${n}" (make n)) numbers);
  eachPlace' = make: lib.mapAttrs' (n: lib.nameValuePair "${n}@") (eachPlace make);
in
{
  options.commonty.sites.servers = {
    enable = lib.mkEnableOption "running the servers of members' sites";
    guest = lib.mkOption {
      type = lib.types.package;
      default = import ../../../core/sites/image.nix { inherit pkgs inputs; };
      defaultText = lib.literalExpression "core/sites/image.nix";
      description = "The system every server's VM runs: its kernel, first program and disk.";
    };
    places = lib.mkOption {
      type = lib.types.str;
      default = "/run/commonty-site-places";
      readOnly = true;
      description = "Where the sites program asks for one: a socket for each place, 1.sock and on.";
    };
    asked = lib.mkOption {
      type = lib.types.attrs;
      default = {
        places = map (n: "${cfg.places}/${n}.sock") numbers;
        inherit within;
        most = cfg.atOnce;
        each_mib = eachMiB;
        inherit share;
      };
      readOnly = true;
      description = "What the sites program is told of them (core/sites/box/src/asked.rs).";
    };
    atOnce = lib.mkOption {
      type = lib.types.ints.positive;
      default = 16;
      description = "The most that run at once; fewer where the box's memory holds fewer (core/sites/box/src/asked.rs).";
    };
    cpus = lib.mkOption {
      type = lib.types.ints.positive;
      default = 1;
    };
    memoryMiB = lib.mkOption {
      type = lib.types.ints.between 256 16384;
      default = 512;
    };
  };

  config = lib.mkIf cfg.enable {
    users.groups.${name} = { };
    users.groups.${starters} = { };
    # it connects to the VMs, and makes nothing in their folders
    users.users.commonty-sites.extraGroups = [ name ];
    systemd.tmpfiles.rules = [
      # a server's starter makes its folder here, sees no other's, and cannot
      # take one away; the folder is the sites program's group's
      "d ${within} 3750 root ${name} -"
      "a+ ${within} - - - - group:${starters}:-wx"
    ];
    # a place for each that runs and as many for those that are ending: the next
    # is not refused for one whose unit is not quite gone. What all may take is
    # the slice's. Each place has a socket and a user of its own, for one
    # template's instances would all be the same user
    systemd.sockets = eachPlace (n: {
      description = "Asks for a site's server, place ${n}";
      wantedBy = [ "sockets.target" ];
      listenStreams = [ "${cfg.places}/${n}.sock" ];
      socketConfig = {
        Accept = true;
        SocketUser = "commonty-sites";
        SocketMode = "0600";
        MaxConnections = 1;
        # a busy box starts them one after the other; none is refused for long
        TriggerLimitIntervalSec = 0;
      };
    });
    # all of them together: a box is there for its members' files first
    systemd.slices.commonty-siteservers = {
      description = "The servers of members' sites";
      sliceConfig = {
        MemoryMax = "${toString share}%";
        MemorySwapMax = 0;
        TasksMax = 64 * cfg.atOnce;
        CPUWeight = 20;
        IOWeight = 20;
      };
    };
    systemd.services = eachPlace' (n: {
      description = "A site's server, in a VM of its own";
      # nothing to look at later, and the next has its place
      unitConfig.CollectMode = "inactive-or-failed";
      serviceConfig = {
        # as root, the only one who may
        ExecStartPre = "+${clear}";
        ExecStart = "${config.commonty.sites.package}/bin/commonty-site-server ${file}";
        StandardInput = "socket";
        StandardOutput = "journal";
        StandardError = "journal";
        # what one that was killed left: nobody else may clear it away
        ExecStopPost = pkgs.writeShellScript "site-server-gone" ''
          for mark in ${kept}/*.folder; do
            [ -L "$mark" ] && ${pkgs.coreutils}/bin/rm -rf -- "$(${pkgs.coreutils}/bin/readlink "$mark")"
          done
          exit 0
        '';
        # a user of its own, so that one hypervisor broken out of has nothing of
        # another site's
        DynamicUser = true;
        User = "site-server-${n}";
        SupplementaryGroups = [
          "kvm"
          starters
        ];
        TimeoutStopSec = 10;
        Slice = "commonty-siteservers.slice";
        ProtectSystem = "strict";
        # no socket or state of the box's others is there to be found
        TemporaryFileSystem = "/run:ro";
        BindPaths = [ within ];
        InaccessiblePaths = [
          "-/data"
          "-/nix/var"
          "-/var/lib"
          "-/var/log"
          "-/etc/ssh"
        ];
        ProtectHome = true;
        MemoryMax = "${toString eachMiB}M";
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
        RestrictSUIDSGID = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        SystemCallArchitectures = "native";
        CapabilityBoundingSet = "";
      };
    });
  };
}
