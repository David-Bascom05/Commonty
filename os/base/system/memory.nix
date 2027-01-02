# Running out of memory (docs/design/os.md, Memory and hangs): a small ZFS
# cache, a reserve the core always keeps, and services shed when the whole box
# is short, each restarted with backoff and left down, reported, when it is
# killed again and again.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  shed = config.commonty.shed;
  mib = 1024 * 1024;
  arc = pkgs.writeShellApplication {
    name = "commonty-arc";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.gawk
      pkgs.gnugrep
      pkgs.kmod
    ];
    text = ''
      # a size given on the kernel's command line wins
      if grep -q 'zfs.zfs_arc_max=' /proc/cmdline; then exit 0; fi
      modprobe zfs
      ram=$(awk '/^MemTotal:/ {print $2 * 1024}' /proc/meminfo)
      max=$((ram / 16))
      [ "$max" -ge ${toString (256 * mib)} ] || max=${toString (256 * mib)}
      [ "$max" -le ${toString (1024 * mib)} ] || max=${toString (1024 * mib)}
      p=/sys/module/zfs/parameters
      # the floor first: the cap is refused unless it is above it
      echo $((max / 2)) >"$p/zfs_arc_min"
      echo "$max" >"$p/zfs_arc_max"
      now=$(awk '$1 == "c_max" {print $3}' /proc/spl/kstat/zfs/arcstats)
      [ "$now" = "$max" ] || { echo "the cache stayed at $now, not $max"; exit 1; }
      echo "ZFS cache at most $((max / ${toString mib})) MiB of $((ram / ${toString mib}))"
    '';
  };
  retry = pkgs.writeShellApplication {
    name = "commonty-shed-retry";
    runtimeInputs = [ config.systemd.package ];
    text = ''
      units=(${toString (map (n: "${n}.service") (lib.attrNames shed))})
      for u in "''${units[@]}"; do
        if systemctl is-failed --quiet "$u"; then
          echo "trying $u again"
          systemctl reset-failed "$u"
          systemctl start --no-block "$u"
        fi
      done
    '';
  };
in
{
  options.commonty.shed = lib.mkOption {
    description = "Services run in commonty.slice, which is shed first when the box is short of memory: restarted with backoff, and left down for a while if they keep failing.";
    default = { };
    type = lib.types.attrsOf (
      lib.types.submodule {
        options = {
          keep = lib.mkOption {
            type = lib.types.bool;
            default = false;
            description = "Killed only once nothing else in the slice can be: storage.";
          };
          cover = lib.mkOption {
            type = lib.types.str;
            description = "What does this service's job while it is down, as the alert says it.";
          };
          restartSec = lib.mkOption {
            type = lib.types.str;
            default = "5s";
          };
          maxDelay = lib.mkOption {
            type = lib.types.str;
            default = "5min";
            description = "The backoff grows from restartSec to this.";
          };
          burst = lib.mkOption {
            type = lib.types.ints.positive;
            default = 5;
            description = "Starts within an hour after which it is left down until the hourly retry.";
          };
        };
      }
    );
  };

  config = {
    systemd.services = lib.mkMerge [
      {
        commonty-arc = {
          description = "Cap the ZFS cache by the box's memory";
          wantedBy = [ "sysinit.target" ];
          before = [ "sysinit.target" ];
          after = [ "systemd-modules-load.service" ];
          unitConfig.DefaultDependencies = false;
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            ExecStart = lib.getExe arc;
          };
        };
        commonty-shed-retry = {
          description = "Try again the services left down after failing again and again";
          serviceConfig = {
            Type = "oneshot";
            ExecStart = lib.getExe retry;
          };
        };
        # sshd puts its own listener at -1000 and hands sessions the unit's
        # score: a -900 here spared an admin's 7.7 GB import over everything
        # else (home1, 2026-12-09)
        sshd = lib.mkIf config.services.openssh.enable {
          serviceConfig.ManagedOOMPreference = "avoid";
        };
        systemd-journald.serviceConfig = {
          OOMScoreAdjust = -900;
          ManagedOOMPreference = "avoid";
        };
      }
      (lib.mapAttrs (_: s: {
        unitConfig = {
          StartLimitIntervalSec = "1h";
          StartLimitBurst = s.burst;
        };
        serviceConfig = {
          Slice = "commonty.slice";
          Restart = "on-failure";
          RestartSec = s.restartSec;
          RestartSteps = 5;
          RestartMaxDelaySec = s.maxDelay;
          ManagedOOMPreference = if s.keep then "avoid" else "none";
          OOMScoreAdjust = if s.keep then 200 else 500;
        };
      }) shed)
    ];
    systemd.timers.commonty-shed-retry = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnActiveSec = "1h";
        OnUnitActiveSec = "1h";
      };
    };

    # the base system (sshd, journald, the update agent, unlock, the report,
    # the tunnel) and the admin's sessions keep this much whatever else wants it
    systemd.slices.system.sliceConfig = {
      MemoryMin = "256M";
      MemoryLow = "384M";
    };
    systemd.slices.user.sliceConfig.MemoryLow = "64M";

    # services, which systemd-oomd watches: when the whole box is short (swap
    # nearly full, or stalled on memory a fifth of a minute) it kills the one
    # using the most
    systemd.slices.commonty = {
      description = "Commonty's services, shed first when memory runs short";
      sliceConfig = {
        ManagedOOMSwap = "kill";
        ManagedOOMMemoryPressure = "kill";
        ManagedOOMMemoryPressureLimit = "50%";
      };
    };
    # members' remote computers, a unit each (core/compute/box, qemu.rs),
    # are shed with the services, and first: less CPU and IO than storage's
    # slice (50), and storage is what oomd and the kernel take last
    systemd.slices.commonty-computers = {
      description = "Members' remote computers";
      sliceConfig = {
        CPUWeight = 20;
        IOWeight = 20;
      };
    };
    systemd.oomd = {
      enable = true;
      settings.OOM = {
        SwapUsedLimit = "80%";
        DefaultMemoryPressureDurationSec = "20s";
      };
    };
  };
}
