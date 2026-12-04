{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.disks;
  pools = [ "tank" ] ++ lib.optional (cfg.data != [ ]) "data";

  redundancy =
    disks:
    if lib.length disks == 1 then
      ""
    else if lib.length disks == 2 then
      "mirror"
    else
      "raidz1";

  disk = pool: boots: index: device: {
    name = "${pool}${toString index}";
    value = {
      type = "disk";
      inherit device;
      content = {
        type = "gpt";
        # every system disk gets the boot partition, so they stay alike; the
        # first one's is used
        partitions =
          lib.optionalAttrs boots {
            boot = {
              size = "1G";
              type = "EF00";
              content = {
                type = "filesystem";
                format = "vfat";
              }
              // lib.optionalAttrs (index == 0) {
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

  pool = name: disks: datasets: {
    type = "zpool";
    mode = redundancy disks;
    options = {
      ashift = "12";
      autotrim = "on";
    };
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
  options.commonty.disks = {
    system = lib.mkOption {
      type = lib.types.nonEmptyListOf lib.types.str;
      description = "Disks of the system pool, one or matching ones: by /dev/disk/by-id while the installer formats them, then by the random /dev/disk/by-partuuid of their zfs partitions. The built system mounts by pool and partition label, never by these.";
    };
    data = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Disks of a separate data pool. Empty: data shares the system pool.";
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
        lib.imap0 (disk "tank" true) cfg.system ++ lib.imap0 (disk "data" false) cfg.data
      );
      zpool = {
        tank = pool "tank" cfg.system (
          {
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
          }
          // lib.optionalAttrs (cfg.data == [ ]) { "enc/data" = fs "/data"; }
        );
      }
      // lib.optionalAttrs (cfg.data != [ ]) {
        data = pool "data" cfg.data { "enc/data" = fs "/data"; };
      };
    };

    boot.supportedFilesystems = [ "zfs" ];
    boot.initrd.systemd.enable = true;
    boot.zfs.forceImportRoot = false;
    services.zfs.autoScrub.enable = true;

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
