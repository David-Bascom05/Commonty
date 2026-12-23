# Minimal NixOS CI guest. Other images declare their real OS/architecture and
# protected resource requirements; the executor never substitutes Linux for one.
{ pkgs, lib, config, ... }:
let
  cfg = config.commonty.ciGuest;
  executor = pkgs.callPackage ./package.nix { };
  engine = pkgs.callPackage ./engine.nix { };
  programs = [ pkgs.git pkgs.bash pkgs.coreutils pkgs.findutils pkgs.gnugrep
    pkgs.gnused pkgs.gawk pkgs.gnutar pkgs.gzip pkgs.nodejs pkgs.python3 pkgs.cacert
    # steps use the guest's own Nix and its store (an install action finds it
    # there and installs none)
    config.nix.package ];
in {
  # an image whose jobs run in another root (images/ubuntu.nix) wraps the
  # engine to enter it, and puts that root's directories first in PATH
  options.commonty.ciGuest = {
    wrapEngine = lib.mkOption { type = lib.types.nullOr lib.types.path; default = null; };
    pathFirst = lib.mkOption { type = lib.types.listOf lib.types.str; default = [ ]; };
    # the image's variables for the steps
    env = lib.mkOption { type = lib.types.attrsOf lib.types.str; default = { }; };
  };
  config = {
  system.stateVersion = "26.05";
  # BIOS (QEMU's SeaBIOS) and UEFI (Cloud Hypervisor's firmware) both boot
  # it: a hybrid disk (image.nix), GRUB on both, no menu wait
  boot.loader.grub.enable = true;
  boot.loader.grub.device = "/dev/vda";
  boot.loader.grub.efiSupport = true;
  boot.loader.grub.efiInstallAsRemovable = true;
  boot.loader.timeout = 0;
  boot.initrd.availableKernelModules = [ "virtio_pci" "virtio_blk" "virtio_console" ];
  # QEMU hands the request on fw_cfg; Cloud Hypervisor on a disk and the
  # result on vsock (docs/design/ci.md, VM engines)
  boot.kernelModules = [ "qemu_fw_cfg" "vmw_vsock_virtio_transport" ];
  boot.growPartition = true;
  fileSystems."/" = { device = "/dev/disk/by-label/nixos"; fsType = "ext4"; autoResize = true; };
  fileSystems."/boot" = { device = "/dev/disk/by-label/ESP"; fsType = "vfat"; options = [ "umask=0077" ]; };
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
    # through the daemon, which holds the store and the substituters
    env = { NIX_REMOTE = "daemon"; } // cfg.env;
  };
  nix.settings.experimental-features = [ "nix-command" "flakes" ];
  # the repository's cache disk, when the box attached one: made on first
  # use, absent for other jobs
  fileSystems."/var/cache/commonty" = {
    device = "/dev/disk/by-id/virtio-commonty-cache";
    fsType = "ext4";
    autoFormat = true;
    options = [ "nofail" "x-systemd.device-timeout=1s" ];
  };
  # what a protected branch's runs built, read before anything is fetched
  nix.settings.extra-substituters = [ "file:///var/cache/commonty/nix?trusted=true&priority=10" ];
  environment.etc."commonty-ci/cache".source = pkgs.writeShellScript "commonty-ci-cache" ''
    set -eu
    export PATH=${lib.makeBinPath [ config.nix.package pkgs.coreutils pkgs.gnugrep pkgs.findutils pkgs.gawk ]}
    cache=/var/cache/commonty
    nix() { command nix --extra-experimental-features nix-command "$@"; }
    used() { df --output=pcent $cache | tail -1 | tr -dc 0-9; }
    case $1 in
      start) nix path-info --all > /run/commonty-ci-paths ;;
      save)
        nix path-info --all | grep -vxF -f /run/commonty-ci-paths | xargs -r \
          nix --extra-experimental-features nix-command copy --to "file://$cache/nix?compression=none" || true
        # evicted by size: the oldest saved entries first, then the store's copies
        while [ "$(used)" -gt 75 ]; do
          old=$(find $cache/home/wrkflw/cache -mindepth 1 -maxdepth 1 -printf '%T@ %p\n' 2>/dev/null | sort -n | head -1 | cut -d' ' -f2-)
          [ -n "$old" ] || break
          find "$old" -delete
        done
        if [ "$(used)" -gt 75 ] && [ -d $cache/nix ]; then find $cache/nix -delete; fi
        ;;
    esac
  '';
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
