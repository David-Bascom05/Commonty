# The disk a site's server boots from (guest.nix), the same for all of them and
# never written: the kernel with its command line, and the store. What the VM
# writes is in its memory and gone with it.
{ pkgs, inputs }:
(import (pkgs.path + "/nixos") {
  system = pkgs.stdenv.hostPlatform.system;
  configuration =
    {
      config,
      lib,
      modulesPath,
      ...
    }:
    {
      imports = [
        ./guest.nix
        ../../os/base/system/kernel.nix
        (modulesPath + "/image/repart.nix")
      ];
      _module.args = { inherit inputs; };
      boot.loader.grub.enable = false;
      boot.initrd.supportedFilesystems = [ "erofs" ];
      fileSystems."/" = {
        device = "tmpfs";
        fsType = "tmpfs";
        options = [
          "mode=0755"
          "size=80%"
        ];
      };
      fileSystems."/nix/store" = {
        device = "/dev/disk/by-partlabel/store";
        fsType = "erofs";
        options = [ "ro" ];
        neededForBoot = true;
      };
      image.repart = {
        name = "commonty-site-guest";
        # what the firmware reads
        sectorSize = 512;
        partitions = {
          esp = {
            contents."/EFI/BOOT/BOOT${lib.toUpper pkgs.stdenv.hostPlatform.efiArch}.EFI".source =
              "${config.system.build.uki}/${config.system.boot.loader.ukiFile}";
            repartConfig = {
              Type = "esp";
              Format = "vfat";
              SizeMinBytes = "96M";
            };
          };
          store = {
            storePaths = [ config.system.build.toplevel ];
            nixStorePrefix = "/";
            repartConfig = {
              Type = "linux-generic";
              Label = "store";
              Format = "erofs";
              Minimize = "best";
            };
          };
        };
      };
    };
}).config.system.build.image
