# The Commonty USB (docs/design/device-backups.md, The Commonty USB): the
# installer grown into a stick that restores a computer, backs one up with
# nothing running, and installs a box. It boots through Ubuntu's signed shim,
# GRUB and kernel (./ubuntu.nix), so an unchanged PC starts it with Secure
# Boot on; the system is NixOS, copied into memory at boot, and the stick is
# never written. It holds nothing of any member's and no admin access.
{
  config,
  lib,
  pkgs,
  modulesPath,
  ...
}:
let
  ubuntu = pkgs.callPackage ./ubuntu.nix { };
  label = "COMMONTYUSB";
  cfg = config.commonty.usb;
in
{
  imports = [
    "${modulesPath}/profiles/minimal.nix"
    ../tools.nix
  ];

  options.commonty.usb = {
    restoreApp = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ./placeholder.nix { };
      description = "What the kiosk runs as `commonty-app --restore-mode`.";
    };
    label = lib.mkOption {
      type = lib.types.str;
      default = label;
      readOnly = true;
      description = "The stick's FAT label, which the first stage finds it by.";
    };
  };

  config = {
    system.stateVersion = "26.05";
    networking.hostName = "commonty-usb";

    # Ubuntu's kernel with its own modules: no NixOS kernel or module is built
    boot.kernelPackages = pkgs.linuxPackagesFor ubuntu.kernel;
    boot.loader.grub.enable = false;
    boot.initrd.includeDefaultModules = false;
    boot.initrd.availableKernelModules = [
      "vfat"
      "nls_cp437"
      "nls_iso8859_1"
      "squashfs"
      "loop"
      "overlay"
      "usb_storage"
      "uas"
      "xhci_pci"
      "ehci_pci"
      "ohci_pci"
      "uhci_hcd"
      "sd_mod"
      "sr_mod"
      "nvme"
      "ahci"
      "mmc_block"
      "sdhci_pci"
      "virtio_pci"
      "virtio_blk"
      "virtio_scsi"
      "hid_generic"
      "usbhid"
      "atkbd"
    ];
    boot.initrd.kernelModules = [
      "loop"
      "overlay"
    ];
    # no partition of the stick, or of any disk, mounted by itself
    boot.kernelParams = [
      "console=ttyS0,115200"
      "console=tty0"
      "systemd.gpt_auto=0"
      "rd.systemd.gpt_auto=0"
    ];

    # The stick is mounted read-only only long enough to copy the system into
    # memory, then unmounted: everything after runs from RAM
    fileSystems = {
      "/" = {
        fsType = "tmpfs";
        options = [ "mode=0755" ];
      };
      "/usb" = {
        device = "/dev/disk/by-label/${label}";
        fsType = "vfat";
        options = [ "ro" ];
        neededForBoot = true;
        noCheck = true;
      };
      "/nix/.ro-store" = {
        fsType = "squashfs";
        device = "/sysroot/usb/nix-store.squashfs";
        options = [
          "loop"
          "threads=multi"
        ];
        neededForBoot = true;
      };
      "/nix/.rw-store" = {
        fsType = "tmpfs";
        options = [ "mode=0755" ];
        neededForBoot = true;
      };
      "/nix/store" = {
        overlay = {
          lowerdir = [ "/nix/.ro-store" ];
          upperdir = "/nix/.rw-store/store";
          workdir = "/nix/.rw-store/work";
        };
        neededForBoot = true;
      };
    };
    boot.initrd.systemd = {
      initrdBin = [ config.boot.initrd.systemd.package.util-linux ];
      services.commonty-usb-to-ram = {
        description = "Copy the system off the stick into memory";
        requiredBy = [ "initrd.target" ];
        before = [
          "sysroot-nix-.ro\\x2dstore.mount"
          "initrd-switch-root.target"
        ];
        unitConfig.RequiresMountsFor = "/sysroot/usb";
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
        };
        path = [
          pkgs.coreutils
          config.boot.initrd.systemd.package.util-linux
        ];
        script = ''
          size=$(stat -c %s /sysroot/usb/nix-store.squashfs)
          mkdir -p /stick
          mount --bind --make-private /sysroot/usb /stick
          umount /sysroot/usb
          mount -t tmpfs -o size=$((size + 16777216)),mode=0755 tmpfs /sysroot/usb
          cp /stick/nix-store.squashfs /sysroot/usb/
          umount /stick
          rmdir /stick
        '';
      };
    };

    hardware.enableRedistributableFirmware = false;
    hardware.firmware = [ pkgs.linux-firmware ];
    networking.networkmanager.enable = true;
    environment.systemPackages = [ pkgs.zfs ];

    # nobody signs in on a console or over the network: the screen is the app
    users.mutableUsers = false;
    users.allowNoPasswordLogin = true;
    users.users.root.hashedPassword = "!";
    users.users.restore = {
      isNormalUser = true;
      uid = 1000;
      hashedPassword = "!";
      extraGroups = [
        "video"
        "input"
        "networkmanager"
      ];
    };
    services.openssh.enable = false;
    nix.enable = false;

    services.cage = {
      enable = true;
      user = "restore";
      program = "${cfg.restoreApp}/bin/commonty-app --restore-mode";
      environment.WLR_RENDERER_ALLOW_SOFTWARE = "1";
    };
    systemd.defaultUnit = "graphical.target";

    # no login prompt on the serial port either
    systemd.services."serial-getty@ttyS0".enable = false;

    # said in the journal and on the serial port, if there is one, once the
    # kiosk shows the app, with whether the firmware booted it with Secure Boot
    systemd.services.commonty-usb-ready = {
      description = "Say the restore screen is up";
      wantedBy = [ "graphical.target" ];
      after = [ "cage-tty1.service" ];
      path = [
        pkgs.procps
        pkgs.coreutils
      ];
      serviceConfig.Type = "oneshot";
      script = ''
        until [ -S /run/user/1000/wayland-0 ] && pgrep -u restore -f 'commonty-app --restore-mode' >/dev/null; do
          sleep 1
        done
        sb=off
        v=/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c
        if [ -e $v ] && [ "$(od -An -tu1 -j4 -N1 $v | tr -d ' ')" = 1 ]; then sb=on; fi
        lockdown=$(cat /sys/kernel/security/lockdown 2>/dev/null || echo unknown)
        line="commonty-usb: restore screen up (Secure Boot $sb, lockdown $lockdown)"
        echo "$line"
        if [ -c /dev/ttyS0 ]; then echo "$line" > /dev/ttyS0 || true; fi
      '';
    };

    system.build.commontyUsb = pkgs.callPackage ./image.nix {
      inherit ubuntu label;
      toplevel = config.system.build.toplevel;
      initrd = "${config.system.build.initialRamdisk}/${config.system.boot.loader.initrdFile}";
      kernelParams = config.boot.kernelParams;
      squashfs = pkgs.callPackage "${modulesPath}/../lib/make-squashfs.nix" {
        storeContents = [ config.system.build.toplevel ];
        comp = "zstd -Xcompression-level 15";
      };
    };
  };
}
