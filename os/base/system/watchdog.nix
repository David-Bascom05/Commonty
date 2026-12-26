# A box that hangs restarts itself (docs/design/os.md, Memory and hangs): the
# machine's own watchdog, or the kernel's software one where it has none, fed
# by systemd. The next boot says whether the watchdog restarted it.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  # the timers on common machines: the one QEMU offers, the ACPI table newer
  # servers describe theirs in, AMD chipsets, Intel chipsets. On other machines
  # (ARM) the firmware's description loads the right driver by itself.
  # None loads by itself: only the first that finds its timer, and only if the
  # machine has no other, so one timer is armed. A second driver is not
  # harmless: the Intel one lifts its chipset's reboot guard while it loads, and
  # a timer the firmware left running restarts the box again mid-boot
  hardware = lib.optionals pkgs.stdenv.hostPlatform.isx86 [
    "i6300esb"
    "wdat_wdt"
    "sp5100_tco"
    "iTCO_wdt"
  ];
  feed = 30;
  # the first that finds its timer; one is all systemd feeds. A driver that
  # found none goes again
  hardwareOne = ''
    for m in ${toString hardware}; do
      [ -e /sys/class/watchdog/watchdog0 ] && break
      modprobe -q "$m" || continue
      [ -e /sys/class/watchdog/watchdog0 ] || modprobe -qr "$m" || true
    done
  '';
  # and the kernel's software one where there is none
  arm = hardwareOne + ''
    if ! [ -e /sys/class/watchdog/watchdog0 ]; then
      echo "no hardware watchdog: the kernel's software one stands in"
      modprobe softdog
    fi
  '';
  watchdog = pkgs.writeShellApplication {
    name = "commonty-watchdog";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.findutils
      pkgs.gnugrep
      pkgs.gnused
      pkgs.kmod
      config.systemd.package
    ];
    text = ''
      # armed in the early boot already, where the box has one
      ${arm}
      # systemd opened no device if none was there when it started
      busctl set-property org.freedesktop.systemd1 /org/freedesktop/systemd1 \
        org.freedesktop.systemd1.Manager RuntimeWatchdogUSec t ${toString (feed * 1000000)}

      # why the last boot ended: the watchdog says if it fired (WDIOF_CARDRESET);
      # otherwise a boot that never stopped cleanly was a power cut, crash or hang
      dir=/var/lib/commonty/watchdog
      mkdir -p "$dir"
      boot=$(cat /proc/sys/kernel/random/boot_id)
      before=$(cat "$dir/running" 2>/dev/null || true)
      if [ "$(cut -d' ' -f3 "$dir/last" 2>/dev/null)" != "$boot" ]; then
        why=clean
        for s in /sys/class/watchdog/*/bootstatus; do
          fired=$(cat "$s" 2>/dev/null || true)
          if [[ "$fired" =~ ^[0-9]+$ ]] && [ $((fired & 0x20)) != 0 ]; then why=watchdog; fi
        done
        if [ "$why" = clean ] && [ -n "$before" ] && [ "$before" != clean ]; then why=unclean; fi
        # a kernel that crashed left its log in the firmware, in parts, kept by
        # systemd-pstore (which makes its folder with the first one): put
        # together in time order, with a line saying what
        crash=
        if [ "$why" != clean ] && [ -e "$dir/running" ]; then
          crash=$(find /var/lib/systemd/pstore -name dmesg.txt -newer "$dir/running" 2>/dev/null || true)
        fi
        # the watchdog's word stands where it fired (a kernel that crashed and
        # then hung); the crash is said beside it
        : >"$dir/crash"
        if [ -n "$crash" ]; then
          if [ "$why" = unclean ]; then why=crashed; fi
          # a record cut short, or with no line to quote, is still a crash: it
          # must not fail the unit, or "running" below is never written and
          # every later boot reads the same record and fails again
          # shellcheck disable=SC2086
          cat $crash | grep -a '^<[0-9]*>\[' | sort -t '[' -k 2 -n -u >"$dir/crash.log" || true
          grep -aE 'BUG:|Oops:|Kernel panic|RIP:|Comm:' "$dir/crash.log" | sed 's/^<[0-9]*>\[ *[0-9.]*\] //' |
            head -n 4 | tr '\n' ' ' | cut -c1-400 >"$dir/crash" || true
        fi
        echo "$why $(date +%s) $boot" >"$dir/last.new"
        mv "$dir/last.new" "$dir/last"
        echo "last boot ended: $why"
      fi
      echo "$boot" >"$dir/running"
    '';
  };
in
{
  systemd.settings.Manager = {
    # systemd itself crashing restarts the box rather than freeze it
    CrashAction = "reboot";
    RuntimeWatchdogSec = "${toString feed}s";
    # a shutdown or restart that hangs is forced after this
    RebootWatchdogSec = "10min";
  };
  boot.blacklistedKernelModules = hardware;

  # From the early boot on: a hang before the disks open, or one in opening
  # them, restarts the box too, and a release on trial uses up a try. systemd
  # opens the device once there is one; waiting to unlock still feeds it. The
  # firmware-described ones (Intel's intel_oc_wdt) and the chipset drivers
  # Intel's iTCO hangs from come by udev, so the early boot waits for it. No
  # software one there: it would keep the system from finding a hardware one
  # the early boot could not (home1 and home3 fell back to it in 0.27)
  boot.initrd.availableKernelModules = hardware ++ [
    "intel_oc_wdt"
    "lpc_ich"
    "i2c_i801"
  ];
  # a kernel that crashes or locks up restarts too, rather than limp on with a
  # dead thread (a ZFS one leaves the pool hung), and keeps its log in the
  # firmware's memory for the next boot to read (pstore)
  boot.kernelParams = [
    "panic=30"
    "oops=panic"
    "softlockup_panic=1"
    "nmi_watchdog=panic"
    # the early boot's journal, below, unthrottled
    "printk.devkmsg=on"
  ];
  # the early boot's journal there too, from notices up (it never reaches the
  # disk): all of it swamped a serial console, and a panic never got as far as
  # restarting in the VM tests
  boot.initrd.systemd.contents."/etc/systemd/journald.conf.d/kmsg.conf".text = ''
    [Journal]
    ForwardToKMsg=yes
    MaxLevelKMsg=notice
  '';
  boot.initrd.systemd.settings.Manager = {
    CrashAction = "reboot";
    RuntimeWatchdogSec = "${toString feed}s";
  };
  # as early as can be: opened and let go without the word that stops it, the
  # timer runs on its own until systemd finds the device seconds later
  boot.initrd.systemd.services.commonty-watchdog = {
    description = "Arm the watchdog";
    wantedBy = [ "sysinit.target" ];
    after = [ "systemd-udev-trigger.service" ];
    before = [ "sysinit.target" ];
    unitConfig.DefaultDependencies = false;
    serviceConfig.Type = "oneshot";
    script = ''
      udevadm settle --timeout=10 || true
    '' + hardwareOne + ''
      if [ -e /dev/watchdog0 ]; then : >/dev/watchdog0 || true; fi
    '';
  };

  systemd.services.commonty-watchdog = {
    description = "The watchdog, and why the last boot ended";
    wantedBy = [ "multi-user.target" ];
    after = [
      "local-fs.target"
      "systemd-udev-trigger.service"
      "systemd-modules-load.service"
      "systemd-pstore.service"
    ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      ExecStart = lib.getExe watchdog;
      # stopped before /var goes, at every clean shutdown
      ExecStop = "${pkgs.bash}/bin/sh -c 'echo clean > /var/lib/commonty/watchdog/running'";
    };
  };
}
