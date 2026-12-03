{ inputs }:
{
  # one box: the fleet's settings, and the box's own facts as the installer
  # wrote them (boxes/<name>.json)
  mkBox =
    {
      name,
      fleet,
      facts,
      secrets ? null,
      modules ? [ ],
    }:
    inputs.nixpkgs.lib.nixosSystem {
      specialArgs = { inherit inputs; };
      modules = [
        inputs.disko.nixosModules.disko
        inputs.lanzaboote.nixosModules.lanzaboote
        ./options.nix
        ./system/base.nix
        ./access/access.nix
        ./disks
        ./system/boot.nix
        ./disks/unlock
        ./access/secrets.nix
        ./updates
        ./alerts
        {
          networking.hostName = name;
          networking.hostId = facts.hostId;
          nixpkgs.hostPlatform = facts.system;
          commonty = {
            inherit fleet;
            inherit (facts) disks initrdModules;
          };
          commonty.secretsFile = secrets;
          commonty.unlock.pcrBank = facts.pcrBank or "sha256";
          commonty.update.timeZone = facts.timeZone or "UTC";
        }
      ]
      ++ modules;
    };
}
