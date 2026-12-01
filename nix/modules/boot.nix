{ lib, pkgs, ... }:
{
  boot.loader.systemd-boot.enable = lib.mkForce false;
  boot.loader.efi.canTouchEfiVariables = true;
  boot.loader.timeout = 3;
  boot.lanzaboote = {
    enable = true;
    pkiBundle = "/var/lib/sbctl";
    configurationLimit = 8;
    # no editing the command line at the boot menu
    settings.editor = false;
    # the box makes its own keys at its first boot and, the firmware being in
    # setup mode as the installer required, enrols them and restarts
    autoGenerateKeys.enable = true;
    autoEnrollKeys = {
      enable = true;
      autoReboot = true;
    };
  };
  environment.systemPackages = [ pkgs.sbctl ];

  # a firmware update changes what the TPM measured, and the disk would stay
  # locked until someone typed its key: never on its own
  services.fwupd.enable = lib.mkForce false;
}
