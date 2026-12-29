# A whole disk saved and put back onto a larger, used one, on a machine of its
# own where root and the kernel's own say over disks are at hand
# (docs/design/device-backups.md, Restoring a computer). The disk holds a small
# system that starts by UEFI: a boot partition with systemd-boot, an encrypted
# partition with the system, and an LVM volume. `restored` starts from the disk
# that was put back, and from nothing else.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  tool = pkgs.callPackage ../../core/backup/package.nix { testing = true; };
  passphrase = "made up for this test";
  disk = serial: size: more: {
    inherit size;
    driveConfig.deviceExtraOpts = {
      inherit serial;
    }
    // more;
  };
  # what starts the small system: it opens the encrypted partition, mounts it
  # and goes on with the program on it
  starter =
    kernel: ciphers:
    let
      modules = pkgs.makeModulesClosure {
        kernel = lib.getOutput "modules" kernel;
        firmware = pkgs.emptyDirectory;
        # some of the ciphers are in the kernel itself
        allowMissing = true;
        rootModules = [
          "virtio_pci"
          "virtio_blk"
          "dm_crypt"
          "ext4"
        ]
        ++ ciphers;
      };
      busybox = "${pkgs.pkgsStatic.busybox}/bin/busybox";
      init = pkgs.writeScript "init" ''
        #!${busybox} sh
        export PATH=/bin
        mkdir -p /dev /proc /sys /run /root /volume
        mount -t devtmpfs none /dev
        mount -t proc none /proc
        mount -t sysfs none /sys
        for m in virtio_pci virtio_blk dm_crypt ext4; do modprobe $m; done
        sleep 1
        printf '%s' '${passphrase}' | cryptsetup open --type luks --key-file=- /dev/disk-root system
        lvm vgchange --sysinit -ay
        mount /dev/mapper/system /root
        # no udev here names it: the second mapping, after the encrypted one
        mount /dev/dm-1 /volume
        echo "volume: $(cat /volume/word)" > /dev/console
        umount /volume
        mount --move /dev /root/dev
        exec switch_root /root /bin/init
      '';
      script = pkgs.runCommand "init" { } ''
        # the disk of the machine it is on: there is one
        substitute ${init} $out --replace-fail /dev/disk-root /dev/vda2
        chmod +x $out
      '';
      link = source: target: { inherit source target; };
    in
    pkgs.makeInitrdNG {
      contents = [
        (link script "/init")
        (link "${modules}/lib/modules" "/lib/modules")
        (link "${pkgs.kmod}/bin/kmod" "/bin/modprobe")
        # the kernel asks for a cipher by itself
        (link "${pkgs.kmod}/bin/kmod" "/sbin/modprobe")
        (link "${lib.getBin pkgs.cryptsetup}/bin/cryptsetup" "/bin/cryptsetup")
        (link "${lib.getBin pkgs.lvm2}/bin/lvm" "/bin/lvm")
      ]
      ++ map (n: link busybox "/bin/${n}") [
        "cat"
        "mkdir"
        "mount"
        "sh"
        "sleep"
        "switch_root"
        "umount"
      ];
    };
in
{
  nodes.maker =
    { config, ... }:
    let
      kernel = config.boot.kernelPackages.kernel;
    in
    {
      virtualisation = {
        memorySize = 3072;
        cores = 2;
        emptyDiskImages = [
          (disk "source" 640 { })
          (disk "target" 896 { })
        ];
      };
      services.lvm.enable = true;
      boot.kernelModules = [
        "dm_crypt"
        "loop"
      ];
      boot.supportedFilesystems = [ "vfat" ];
      environment.systemPackages = with pkgs; [
        tool
        cryptsetup
        dosfstools
        e2fsprogs
        lvm2
        util-linux
      ];
      environment.etc = {
        "made/kernel".source = "${kernel}/${config.system.boot.loader.kernelFile}";
        "made/initrd".source = "${starter kernel config.boot.initrd.luks.cryptoModules}/initrd";
        "made/loader.efi".source =
          "${pkgs.systemd}/lib/systemd/boot/efi/systemd-boot${pkgs.stdenv.hostPlatform.efiArch}.efi";
        "made/busybox".source = "${pkgs.pkgsStatic.busybox}/bin/busybox";
      };
    };

  nodes.restored = {
    virtualisation = {
      memorySize = 1024;
      useEFIBoot = true;
      directBoot.enable = false;
      diskImage = null;
      emptyDiskImages = [ (disk "target" 896 { bootindex = "1"; }) ];
    };
  };

  passthru.scriptEnv = {
    inherit passphrase;
    fallback = "BOOT${lib.toUpper pkgs.stdenv.hostPlatform.efiArch}.EFI";
  };
}
