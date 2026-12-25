args:
{ pkgs, lib, ... }@machine:
let
  # each a machine of its own on GitHub (.github/vm-plan.py); whole, one after
  # another
  parts = [
    "homes"
    "losses"
    "removal"
  ];
in
lib.recursiveUpdate (import ./storage.nix args machine) {
  passthru = {
    inherit parts;
    scriptEnv.parts = builtins.toJSON parts;
  };
}
