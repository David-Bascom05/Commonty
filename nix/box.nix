{ inputs }:
{
  # one box from the fleet's settings and the box's own facts
  mkBox =
    {
      name,
      fleet,
      facts,
      modules ? [ ],
    }:
    inputs.nixpkgs.lib.nixosSystem {
      specialArgs = { inherit inputs; };
      modules = [
        ./os.nix
        {
          commonty = {
            inherit fleet;
          }
          // facts.commonty;
          networking.hostName = name;
          nixpkgs.hostPlatform = facts.system;
        }
        (facts.module or { })
      ]
      ++ modules;
    };
}
