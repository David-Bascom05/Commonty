# The released storage programs beside this tree's (released.py)
{ pkgs }:
let
  released = import ./released-package.nix { inherit pkgs; };
  this = pkgs.callPackage ../../core/storage/package.nix { quick = true; };
in
pkgs.runCommand "storage-released"
  {
    nativeBuildInputs = [
      pkgs.python3
      pkgs.openssl
    ];
  }
  ''
    python3 -I ${./released.py} ${released}/bin ${this}/bin | tee $out
    test "''${PIPESTATUS[0]}" = 0
  ''
