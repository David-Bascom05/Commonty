{ inputs, ... }:
{
  imports = [
    inputs.disko.nixosModules.disko
    inputs.lanzaboote.nixosModules.lanzaboote
    ./modules/options.nix
    ./modules/base.nix
    ./modules/access.nix
    ./modules/disks.nix
    ./modules/boot.nix
    ./modules/facts.nix
    ./modules/unlock
    ./modules/secrets.nix
    ./modules/update.nix
  ];
}
