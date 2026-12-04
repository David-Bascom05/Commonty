{
  description = "Charon + Aeneas, pinned, for proving core/storage/core";

  inputs.aeneas.url = "github:AeneasVerif/aeneas/bdd300bddcc9704c6c46273d38478ed30af1c5f3";

  outputs = { self, aeneas }:
    let
      system = "x86_64-linux";
      pkgs = aeneas.inputs.nixpkgs.legacyPackages.${system};
      a = aeneas.packages.${system};
    in {
      packages.${system} = {
        inherit (a) aeneas charon;
        default = pkgs.symlinkJoin { name = "aeneas-charon"; paths = [ a.aeneas a.charon ]; };
      };
      devShells.${system}.default = pkgs.mkShell { packages = [ a.aeneas a.charon ]; };
    };
}
