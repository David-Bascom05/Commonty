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
        ./access/tunnel.nix
        ./updates
        ./alerts
        ./storage
        {
          networking.hostName = name;
          networking.hostId = facts.hostId;
          nixpkgs.hostPlatform = facts.system;
          commonty = {
            inherit fleet;
            inherit (facts) disks initrdModules;
          };
          commonty.secretsFile = secrets;
          # the top-level names, which sops leaves readable
          commonty.secretNames =
            if secrets == null then
              [ ]
            else
              builtins.concatMap (
                line:
                let
                  m = builtins.match "([a-z0-9-]+):.*" line;
                in
                if m == null || builtins.head m == "sops" then [ ] else m
              ) (inputs.nixpkgs.lib.splitString "\n" (builtins.readFile secrets));
          commonty.unlock.pcrBank = facts.pcrBank or "sha256";
          commonty.update.timeZone = facts.timeZone or "UTC";
          # a box keeps the owner's files once its facts say where it is
          # ("storage": {"region": ..., "home": ...}) and the fleet has an owner
          commonty.storage = inputs.nixpkgs.lib.mkIf (facts ? storage && fleet ? storageOwner) (
            { enable = true; } // (facts.storage or { })
          );
        }
      ]
      ++ modules;
    };
}
