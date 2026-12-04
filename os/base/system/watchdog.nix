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
  # the timers on common machines: Intel chipsets, AMD chipsets, the ACPI
  # table newer servers describe theirs in, and the one QEMU offers. On other
  # machines (ARM) the firmware's description loads the right driver by itself
  hardware = lib.optionals pkgs.stdenv.hostPlatform.isx86 [
    "iTCO_wdt"
    "sp5100_tco"
    "wdat_wdt"
    "i6300esb"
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
  # so a hang before the disks open is caught as well (the early boot's own
  # watchdog setting is with the updates)
  boot.initrd.availableKernelModules = hardware;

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
