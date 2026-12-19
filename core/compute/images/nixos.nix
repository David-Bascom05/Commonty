# The NixOS image a remote computer can start from (docs/design/compute.md,
# Remote computers). The rest comes from the computer's first-boot seed
# (core/compute/box/src/seed.rs): the owner's login and keys, public DNS, and
# its NICs' settings. What the other OS images get from the seed, this one
# has built in (computer.nix): the guest agent, /home on the second disk;
# and sshd.
{ config, lib, pkgs, ... }:
{
  imports = [ ./computer.nix ];
  system.stateVersion = "25.11";

  networking.firewall.enable = true;

  # SSH is reached over the private networks: QEMU's own network takes
  # nothing in, so port 22 is open only there
  services.openssh = {
    enable = true;
    openFirewall = true;
    settings = {
      PasswordAuthentication = false;
      KbdInteractiveAuthentication = false;
      PermitRootLogin = "no";
    };
  };

  # the box says when this computer's image has a newer version
  # (/run/commonty-image.json, docs/design/images.md, Computers)
  environment.loginShellInit = ''
    if [ -r /run/commonty-image.json ] && grep -q '"newer":true' /run/commonty-image.json; then
      echo "A newer version of this computer's image is ready: Reset system, keep my files, in the app's Computers page."
    fi
  '';

  users.mutableUsers = true;
  security.sudo.wheelNeedsPassword = false;
  nix.settings.experimental-features = [ "nix-command" "flakes" ];
  environment.systemPackages = with pkgs; [ git curl vim ];
}
