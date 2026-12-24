{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.disks;
  # No RAID inside a box: storage keeps its copies across disks and boxes. The
  # system is the first system disk alone; every other disk is a pool of its own
  systemDisk = lib.head cfg.system;
  dataDisks = lib.tail cfg.system ++ cfg.data;
  dataPools = lib.imap0 (i: _: "data${toString i}") dataDisks;
  pools = [ "tank" ] ++ dataPools;

  disk = name: pool: boots: device: {
    inherit name;
    value = {
      type = "disk";
      inherit device;
      content = {
        type = "gpt";
        partitions =
          lib.optionalAttrs boots {
            boot = {
              size = "1G";
              type = "EF00";
              content = {
                type = "filesystem";
                format = "vfat";
                mountpoint = "/boot";
                mountOptions = [ "umask=0077" ];
              };
            };
          }
          // {
            zfs = {
              size = "100%";
              content = {
                type = "zfs";
                inherit pool;
              };
            };
          };
      };
    };
  };

  fs = mountpoint: {
    type = "zfs_fs";
    inherit mountpoint;
    options.mountpoint = "legacy";
  };

  pool = name: datasets: {
    type = "zpool";
    options = {
      ashift = "12";
      autotrim = "on";
    }
    # a data disk that fails gives its readers and writers errors, not a hang:
    # the rest of the box goes on
    // lib.optionalAttrs (name != "tank") { failmode = "continue"; };
    rootFsOptions = {
      mountpoint = "none";
      compression = "zstd";
      acltype = "posixacl";
      xattr = "sa";
      atime = "off";
    };
    datasets = {
      # everything lives under this, and so is encrypted
      enc = {
        type = "zfs_fs";
        options = {
          mountpoint = "none";
          encryption = "aes-256-gcm";
          keyformat = "raw";
          keylocation = "file:///run/commonty/${name}.key";
        };
      };
    }
    // datasets;
  };
in
{
  imports = [
    ./release.nix
    ./back.nix
  ];

  options.commonty.disks = {
    system = lib.mkOption {
      type = lib.types.nonEmptyListOf lib.types.str;
      description = "The system disk: by /dev/disk/by-id while the installer formats it, then by the random /dev/disk/by-partuuid of its zfs partition. Only the first is the system's; any more are data disks, as boxes from before one pool a disk listed them.";
    };
    data = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Data disks, each a pool of its own (data0, data1, ...), never mirrored or striped: storage keeps its copies across disks and boxes.";
    };
    pools = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      readOnly = true;
      default = pools;
      description = "The box's pools: the system's (tank) first, then one per data disk.";
    };
    dataPools = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      readOnly = true;
      default = dataPools;
      description = "One pool per data disk, each mounted at /disks/<pool>; a pool that fails takes only its own disk's data away.";
    };
    reserve = lib.mkOption {
      type = lib.types.str;
      default = "40G";
      description = "Room in the system pool that data can never take.";
    };
  };

  config = {
    disko.devices = {
      disk = lib.listToAttrs (
        [ (disk "tank0" "tank" true systemDisk) ] ++ lib.zipListsWith (p: d: disk p p false d) dataPools dataDisks
      );
      zpool = {
        tank = pool "tank" {
          "enc/system" = {
            type = "zfs_fs";
            options = {
              mountpoint = "none";
              reservation = cfg.reserve;
            };
          };
          "enc/system/root" = fs "/";
          "enc/system/nix" = fs "/nix";
          "enc/system/var" = fs "/var";
          "enc/data" = fs "/data";
        };
      }
      // lib.genAttrs dataPools (p: pool p {
        # a disk that fails or is gone leaves the box booting without it
        # (and never holds up a shutdown: its unmount waits at most 15 seconds)
        "enc/data" = fs "/disks/${p}" // {
          mountOptions = [
            "defaults"
            "nofail"
            "x-systemd.mount-timeout=15s"
          ];
        };
      });
    };

    boot.supportedFilesystems = [ "zfs" ];
    boot.initrd.systemd.enable = true;
    boot.zfs.forceImportRoot = false;
    services.zfs.autoScrub.enable = true;

    commonty.disks.release = dataPools;
    commonty.disks.back.devices = lib.listToAttrs (lib.zipListsWith lib.nameValuePair dataPools dataDisks);

    systemd.services.commonty-disk-check = {
      description = "Nothing on this box's pools sits outside their encrypted root";
      wantedBy = [ "multi-user.target" ];
      after = [ "local-fs.target" ];
      path = [ config.boot.zfs.package ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${
          pkgs.writeShellApplication {
            name = "commonty-disk-check";
            text = builtins.readFile ./disk-check.sh;
          }
        }/bin/commonty-disk-check ${toString pools}";
      };
    };
  };
}
