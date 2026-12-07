# Minimal NixOS CI guest. Other images declare their real OS/architecture and
# protected resource requirements; the executor never substitutes Linux for one.
{ pkgs, lib, config, ... }:
let
  cfg = config.commonty.ciGuest;
  executor = pkgs.callPackage ./package.nix { };
  engine = pkgs.callPackage ./engine.nix { };
  programs = [ pkgs.git pkgs.bash pkgs.coreutils pkgs.findutils pkgs.gnugrep
    pkgs.gnused pkgs.gawk pkgs.gnutar pkgs.gzip pkgs.nodejs pkgs.python3 pkgs.cacert ];
in {
  # an image whose jobs run in another root (images/ubuntu.nix) wraps the
  # engine to enter it, and puts that root's directories first in PATH
  options.commonty.ciGuest = {
    wrapEngine = lib.mkOption { type = lib.types.nullOr lib.types.path; default = null; };
    pathFirst = lib.mkOption { type = lib.types.listOf lib.types.str; default = [ ]; };
  };
  config = {
  system.stateVersion = "26.05";
  boot.loader.grub.enable = true;
  boot.loader.grub.device = "/dev/vda";
  boot.initrd.availableKernelModules = [ "virtio_pci" "virtio_blk" "virtio_console" ];
  boot.kernelModules = [ "qemu_fw_cfg" ];
  boot.growPartition = true;
  fileSystems."/" = { device = "/dev/disk/by-label/nixos"; fsType = "ext4"; autoResize = true; };
  swapDevices = [ ];
  networking.hostName = "ci-guest";
  networking.useDHCP = true;
  networking.nameservers = [ "1.1.1.1" "1.0.0.1" ];
  services.openssh.enable = false;
  services.getty.autologinUser = null;
  environment.systemPackages = programs ++ [ executor engine ];
  environment.etc."commonty-ci/guest.json".text = builtins.toJSON {
    engine = if cfg.wrapEngine == null then lib.getExe engine
      else "${pkgs.writeShellScript "wrkflw-wrapped" ''exec ${cfg.wrapEngine} ${lib.getExe engine} "$@"''}";
    git = lib.getExe pkgs.git;
    path = lib.concatStringsSep ":" (cfg.pathFirst ++ [ (lib.makeBinPath (programs ++ [ executor engine ])) ]);
    exporter = lib.getExe executor;
    artifacts = "/var/lib/commonty-ci/artifacts";
  };
  systemd.services.commonty-ci-guest = {
    wantedBy = [ "multi-user.target" ];
    after = [ "local-fs.target" "network.target" ];
    serviceConfig = {
      Type = "oneshot";
      ExecStart = "${lib.getExe executor} guest";
      ExecStopPost = "${pkgs.systemd}/bin/poweroff --force";
      UMask = "0077";
      Restart = "no";
    };
  };
  };
}
