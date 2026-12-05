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
  watchdog = pkgs.writeShellApplication {
    name = "commonty-watchdog";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.kmod
      config.systemd.package
    ];
    text = ''
      # the first that finds its timer; one is all systemd feeds
      for m in ${toString hardware}; do
        [ -e /sys/class/watchdog/watchdog0 ] || modprobe -q "$m" || true
      done
      if ! [ -e /sys/class/watchdog/watchdog0 ]; then
        echo "no hardware watchdog: the kernel's software one stands in"
        modprobe softdog
      fi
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
          [ -e "$s" ] && [ $(($(cat "$s") & 0x20)) != 0 ] && why=watchdog
        done
        if [ "$why" = clean ] && [ -n "$before" ] && [ "$before" != clean ]; then why=unclean; fi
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
    RuntimeWatchdogSec = "${toString feed}s";
    # a shutdown or restart that hangs is forced after this
    RebootWatchdogSec = "10min";
  };
  boot.blacklistedKernelModules = hardware;

  systemd.services.commonty-watchdog = {
    description = "The watchdog, and why the last boot ended";
    wantedBy = [ "multi-user.target" ];
    after = [
      "local-fs.target"
      "systemd-udev-trigger.service"
      "systemd-modules-load.service"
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
