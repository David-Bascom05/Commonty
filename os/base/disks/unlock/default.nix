# Opening the disks at boot, from two halves (docs/design/os.md, Unlock)
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.unlock;
  pools = config.commonty.disks.pools;
  tools = [
    pkgs.age
    pkgs.coreutils
    pkgs.curl
    pkgs.gawk
    pkgs.iproute2
    pkgs.iputils
    pkgs.openssl
    pkgs.tpm2-tools
    pkgs.util-linux
    config.boot.zfs.package
  ];
  settings = {
    BOX = config.networking.hostName;
    URL = config.commonty.fleet.unlockUrl;
    RECOVERY = config.commonty.fleet.recoveryRecipient;
    POOLS = toString pools;
    PCR_BANK = cfg.pcrBank;
    # where a box waiting at boot says so (docs/design/os.md, Reporting and alerts)
    ALERTS = lib.optionalString (config.commonty.fleet.alertsUrl != null) config.commonty.fleet.alertsUrl;
  };
  program =
    name: script:
    pkgs.writeShellApplication {
      inherit name;
      runtimeInputs = tools;
      runtimeEnv = settings;
      text = builtins.readFile ./lib.sh + builtins.readFile script;
    };
  install = program "commonty-install-key" ./install.sh;
  enrol = program "commonty-enrol" ./enrol.sh;
  poolKey = program "commonty-pool-key" ./pool-key.sh;
  atBoot = pkgs.writeShellScript "commonty-unlock" (
    "set -euo pipefail\n"
    + lib.toShellVars (
      settings
      // {
        WAIT = cfg.wait;
        GIVE_UP = cfg.giveUp;
      }
    )
    + "\n"
    + builtins.readFile ./lib.sh
    + builtins.readFile ./boot.sh
  );
in
{
  options.commonty.unlock = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Two-half unlock. Off only in tests of other things, which bring their own keys.";
    };
    pcrBank = lib.mkOption {
      type = lib.types.enum [
        "sha256"
        "sha1"
      ];
      default = "sha256";
      description = "The TPM's boot measurements the disk key is tied to. SHA-1 only for a machine without SHA-256; the install finds out.";
    };
    giveUp = lib.mkOption {
      type = lib.types.ints.positive;
      default = 600;
      description = "Seconds a release still on trial waits to unlock before it restarts: two tries, then the release before it.";
    };
    wait = lib.mkOption {
      type = lib.types.ints.positive;
      default = 30;
      description = "Seconds between asks at boot, during which a key can be typed. Doubles, up to five minutes, while the unlock service cannot be reached or the TPM fails.";
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ install ];

    # a data disk plugged in after boot is unlocked as at boot (../back.sh),
    # one user of the TPM at a time
    commonty.disks.back.keyCommand = "${pkgs.writeShellScript "commonty-pool-key-tpm" ''
      exec ${config.commonty.tpm.run} ${lib.getExe poolKey} "$@"
    ''}";

    # the system pool's key comes from the unlock below, never from a prompt of
    # ZFS's own; a data pool, opened after boot, from the file the unlock leaves
    boot.zfs.requestEncryptionCredentials = map (p: "${p}/enc") config.commonty.disks.dataPools;

    boot.initrd.systemd.tpm2.enable = true;
    boot.initrd.availableKernelModules = [
      "tpm_crb"
      "tpm_tis"
    ];
    # to read this box's files from the boot partition
    boot.initrd.kernelModules = [
      "vfat"
      "nls_cp437"
      "nls_iso8859-1"
    ];
    # never a shell on the console of a box that has not unlocked
    boot.initrd.systemd.emergencyAccess = false;

    # any cable, any house: the address is whatever the router gives
    boot.initrd.network.enable = true;
    boot.initrd.network.flushBeforeStage2 = true;
    boot.initrd.systemd.network.networks."10-wired" = {
      matchConfig.Type = "ether";
      networkConfig.DHCP = "yes";
    };

    boot.initrd.systemd.initrdBin = tools;
    boot.initrd.systemd.storePaths = [ atBoot ];
    boot.initrd.systemd.contents."/etc/ssl/certs/ca-certificates.crt".source =
      "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";

    boot.initrd.systemd.services.commonty-unlock = {
      description = "Open the disks";
      requiredBy = [ "sysroot.mount" ];
      before = [ "sysroot.mount" ];
      requires = [ "zfs-import-tank.service" ];
      after = [
        "zfs-import-tank.service"
        "systemd-networkd.service"
        "dev-tpmrm0.device"
      ];
      wants = [
        "systemd-networkd.service"
        "dev-tpmrm0.device"
      ];
      unitConfig.DefaultDependencies = false;
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${atBoot}";
        TimeoutStartSec = "infinity";
      };
    };

    # the keys are needed until the last pool is mounted, and never after
    systemd.services.commonty-forget-keys = {
      description = "Remove the disk keys from memory's filesystem";
      wantedBy = [ "multi-user.target" ];
      unitConfig.RequiresMountsFor = "/data";
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${pkgs.coreutils}/bin/rm -rf /run/commonty";
      };
    };

    systemd.services.commonty-enrol = {
      description = "Enrol with the unlock service, or check in with it";
      wants = [ "network-online.target" ];
      after = [
        "network-online.target"
        "commonty-forget-keys.service"
      ];
      restartIfChanged = false;
      serviceConfig = {
        Type = "oneshot";
        # one user of the TPM at a time (os/base/alerts)
        ExecStart = "${config.commonty.tpm.run} ${lib.getExe enrol}";
        # the core: last for the kernel to kill, and kept from systemd-oomd
        # (os/base/system/memory.nix)
        OOMScoreAdjust = -900;
        ManagedOOMPreference = "avoid";
      };
    };
    systemd.timers.commonty-enrol = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnActiveSec = "1min";
        # each check-in is a Worker request and three KV reads
        # (docs/internal/cloudflare-budget.md); where the box is changes rarely
        OnUnitActiveSec = "60min";
      };
    };
  };
}
