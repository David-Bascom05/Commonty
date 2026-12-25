# The installer: the stock NixOS one, with the admin's keys. `commonty stick`
# adds the ticket and writes it
fleet:
{ modulesPath, ... }:
{
  imports = [
    "${modulesPath}/installer/cd-dvd/installation-cd-minimal.nix"
    ./proof.nix
    ./firmware.nix
    ./tools.nix
    ../base/system/kernel.nix
  ];
  # the boot menus' pictures, made by app/logo/generate.py; NixOS's theme
  # would draw its own logo over the UEFI one
  isoImage.splashImage = ./splash-bios.png;
  isoImage.efiSplashImage = ./splash-efi.png;
  isoImage.grubTheme = null;
  services.openssh.enable = true;
  users.users.root.openssh.authorizedKeys.keys = fleet.adminKeys;
  boot.supportedFilesystems = [ "zfs" ];
  networking.hostId = "00000001";
  services.getty.helpLine = ''

    Commonty installer. Plug in a network cable: the admin's machine finds this
    one by itself. If it cannot, compare by hand:
      ip -4 -brief address
      ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub
    In the firmware settings, set it to power on after a power cut: nothing
    here can check that.
  '';
}
