# Releases on the box (docs/design/os.md, Releases and Bad releases): fetch,
# try, and keep or go back
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.update;
  fleet = config.commonty.fleet;
  agent = pkgs.callPackage ../../../core/cli/package.nix { agentOnly = true; };
  # the question to the alerts service, signed with the box's TPM key
  ask = pkgs.writeShellApplication {
    name = "commonty-rollout-ask";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.curl
      pkgs.jq
      pkgs.openssl
      pkgs.tpm2-tools
    ];
    runtimeEnv = {
      BOX = config.networking.hostName;
      ALERTS = fleet.alertsUrl;
      PCR_BANK = config.commonty.unlock.pcrBank;
    };
    text = builtins.readFile ../disks/unlock/lib.sh + builtins.readFile ./ask.sh;
  };
  # CI's keys (releaseProvenance.keys) are named "ci": the agent asks for build
  # provenance of what they sign (core/cli/src/shared/admission.rs)
  ciKeys = map (k: lib.concatStringsSep " " (lib.take 2 (lib.splitString " " k))) (
    if fleet.releaseProvenance == null then [ ] else fleet.releaseProvenance.keys
  );
  isCi = key: lib.elem (lib.concatStringsSep " " (lib.take 2 (lib.splitString " " key))) ciKeys;
  signers = pkgs.writeText "allowed-signers" (
    lib.concatMapStrings (
      key:
      "${
        if isCi key then "ci" else "admin"
      } namespaces=\"commonty-release,commonty-release-index,commonty-release-log\" ${key}\n"
    ) fleet.releaseKeys
  );
  admission = pkgs.writeText "release-admission.json" (
    builtins.toJSON {
      log = fleet.releaseLog;
      provenance = fleet.releaseProvenance;
    }
  );
  # one update at a time, whichever service started it
  lock = [
    "${pkgs.util-linux}/bin/flock"
    "--close"
    "/run/commonty-update.lock"
  ];
  command =
    step: extra:
    lib.escapeShellArgs (
      lib.optionals (step == "update") lock
      ++ [
        (lib.getExe' agent "commonty-agent")
        "--name=${config.networking.hostName}"
        "--signers=${signers}"
        "--admission=${admission}"
        "--deadline=${toString cfg.deadline}"
      ]
      ++ map (s: "--source=${s}") fleet.releaseSources
      ++ map (c: "--cache=${c}") fleet.releaseCaches
      ++ lib.optional (cfg.window != null) "--window=${cfg.window}"
      # never restart into disks that could not be opened again
      ++ lib.optional config.commonty.unlock.enable "--before-restart=systemctl start commonty-enrol.service"
      # whether this box's wave of a release has started, as the alerts service has it
      # one user of the TPM at a time (os/base/alerts)
      ++ lib.optional (
        fleet.alertsUrl != null && config.commonty.unlock.enable
      ) "--rollout=${config.commonty.tpm.run} ${lib.getExe ask}"
      ++ lib.optional (!cfg.proveBoot) "--no-boot-proof"
      ++ [ "--notice=${toString cfg.notice}" ]
      ++ map (w: "--signature-retry=${toString w}") cfg.signatureRetries
      ++ lib.optional config.commonty.tunnel.enable "--tunnel=http://${config.commonty.tunnel.metrics}/ready"
      ++ extra
      ++ [ step ]
    );
  updater = description: extra: {
    inherit description;
    environment = {
      TZ = cfg.timeZone;
      TZDIR = "${pkgs.tzdata}/share/zoneinfo";
    };
    wants = [ "network-online.target" ];
    after = [
      "network-online.target"
      "commonty-boot-check.service"
    ];
    path = needs;
    # it switches the system it is part of: never restarted by that
    restartIfChanged = false;
    unitConfig.X-StopOnRemoval = false;
    serviceConfig = {
      Type = "oneshot";
      ExecStart = command "update" extra;
      TimeoutStartSec = "infinity";
      # the core: last for the kernel to kill, and kept from systemd-oomd
      # (os/base/system/memory.nix)
      OOMScoreAdjust = -900;
      ManagedOOMPreference = "avoid";
    };
  };
  needs = [
    config.nix.package
    config.systemd.package
    config.boot.zfs.package
    pkgs.bash
    pkgs.coreutils
    pkgs.curl
    pkgs.openssh
  ];
in
{
  options.commonty.update = {
    interval = lib.mkOption {
      type = lib.types.str;
      default = "5min";
      description = "How often the box looks for a release.";
    };
    window = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = "3-5";
      description = "The hours, where the box is, in which it restarts itself for a release. null: any hour.";
    };
    notice = lib.mkOption {
      type = lib.types.ints.unsigned;
      default = 1800;
      description = "Seconds ahead that the box says it restarts (/run/commonty-restart-at), for those using it. Less only in tests.";
    };
    timeZone = lib.mkOption {
      type = lib.types.str;
      default = "UTC";
      description = "Where the box is: only the restart window goes by it. Clocks and logs stay UTC.";
    };
    proveBoot = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Restart, in the window, into a release that was switched to: it is not healthy until it has booted. Off only in tests of other things.";
    };
    signatureRetries = lib.mkOption {
      type = lib.types.listOf lib.types.ints.unsigned;
      default = [
        15
        45
        120
      ];
      description = "Seconds to wait before each new try after a signature that does not check out: right after a release, a cache can serve a new file beside an old signature. Empty: the agent's own (15, 45 and 120).";
    };
    deadline = lib.mkOption {
      type = lib.types.ints.positive;
      default = 600;
      description = "Seconds a release has to become healthy before the box goes back.";
    };
  };

  config = lib.mkIf (fleet.releaseSources != [ ]) {
    # Part of the signed closure/manifest. Older agents cannot safely carry
    # the monotonic authorization and withdrawal records through a rollback.
    environment.etc."commonty/update-state-protocol".text = "2\n";
    environment.etc."commonty/release-signers".source = signers;
    environment.etc."commonty/release-admission.json".source = admission;
    # a new entry has two tries at booting well, then the one before it boots
    boot.lanzaboote.bootCounting.initialTries = 2;

    # an early boot that fails restarts, and so uses up a try, instead of
    # sitting at a dead prompt (and one that crashes or hangs:
    # os/base/system/watchdog.nix)
    boot.initrd.systemd.services.commonty-initrd-failed = {
      description = "Restart after a failed early boot";
      wantedBy = [ "emergency.target" ];
      unitConfig.DefaultDependencies = false;
      serviceConfig.Type = "oneshot";
      script = ''
        sleep 20
        systemctl --force reboot
      '';
    };

    # the proof of a release that was restarted into. The boot only counts as
    # good once this has passed.
    systemd.services.commonty-boot-check = {
      description = "Prove the release this box restarted into";
      wantedBy = [ "multi-user.target" ];
      requiredBy = [ "boot-complete.target" ];
      before = [ "boot-complete.target" ];
      wants = [ "network-online.target" ];
      after = [
        "network-online.target"
        "sshd.service"
        "commonty-disk-check.service"
      ];
      path = needs;
      restartIfChanged = false;
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = command "boot-check" [ ];
        # the core: last for the kernel to kill, and kept from systemd-oomd
        # (os/base/system/memory.nix)
        OOMScoreAdjust = -900;
        ManagedOOMPreference = "avoid";
        TimeoutStartSec = cfg.deadline + 120;
      };
    };

    systemd.services.commonty-update = updater "Look for a newer release and try it" [ ];
    # the same, started by the admin (`commonty update`): a restart a release
    # needs is said and done `notice` later, instead of in the window
    systemd.services.commonty-update-now =
      updater "Take the newest release now, outside the restart window"
        [ "--now" ];
    systemd.services.commonty-update-at-once =
      updater "Take the newest release now, and restart into it at once"
        [
          "--now"
          "--at-once"
        ];
    systemd.timers.commonty-update = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnActiveSec = cfg.interval;
        OnUnitActiveSec = cfg.interval;
        RandomizedDelaySec = "30s";
      };
    };
  };
}
