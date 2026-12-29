# The disk a site's server boots from (guest.nix), the same for all of them and
# never written: the kernel with its command line, and the store. What the VM
# writes is in its memory and gone with it.
{ pkgs, inputs }:
let
  system = import (pkgs.path + "/nixos") {
  system = pkgs.stdenv.hostPlatform.system;
  configuration =
    {
      config,
      lib,
      modulesPath,
      ...
    }:
    let
      kernel = lib.getOutput "modules" config.boot.kernelPackages.kernel;
      few = pkgs.makeModulesClosure {
        inherit kernel;
        firmware = pkgs.emptyDirectory;
        rootModules =
          config.boot.initrd.availableKernelModules
          ++ config.boot.initrd.kernelModules
          ++ config.boot.kernelModules
          ++ [
            "erofs"
            "overlay"
            "loop"
          ];
        allowMissing = true;
      };
      # with the lists that are read when the first system is made of these
      modules = pkgs.runCommand "site-guest-modules" { } ''
        cp -r --no-preserve=mode ${few} $out
        cp ${kernel}/lib/modules/*/modules.{order,builtin,builtin.modinfo} $out/lib/modules/*/
      '';
    in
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
      # of the kernel's modules only those such a VM has a use for
      system.modulesTree = lib.mkForce [ modules ];
      image.repart = {
        mkfsOptions.erofs = [
          "-zlz4hc,12"
          "-C65536"
        ];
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
};
in
system.config.system.build.image.overrideAttrs (o: { passthru = (o.passthru or { }) // { inherit system; }; })
