# A disk saved while the computer uses it, as it was at one moment
# (core/backup/src/still.rs, running.rs)
{ inputs, self }:
{ pkgs, lib, ... }:
{
  nodes.machine = {
    virtualisation = {
      memorySize = 3072;
      cores = 2;
      emptyDiskImages =
        let
          disk = serial: size: {
            inherit size;
            driveConfig.deviceExtraOpts = { inherit serial; };
          };
        in
        [
          (disk "source" 1024)
          (disk "target" 1200)
        ];
    };
    services.lvm.enable = true;
    boot.kernelModules = [
      "dm_crypt"
      "loop"
    ];
    boot.supportedFilesystems = {
      btrfs = true;
      vfat = true;
      xfs = true;
    };
    environment.systemPackages = [
      (pkgs.callPackage ../../core/backup/package.nix { testing = true; })
      pkgs.cryptsetup
      pkgs.lvm2
      pkgs.util-linux
    ];
  };
}
