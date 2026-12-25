args:
{ pkgs, lib, ... }@machine:
let
  # each a machine of its own on GitHub (.github/vm-plan.py); whole, one after
  # another
  parts = [
    "signed"
    "unhealthy"
    "hangs"
    "flat"
  ];
in
lib.recursiveUpdate (import ./releases.nix args machine) {
  passthru = {
    inherit parts;
    scriptEnv.parts = builtins.toJSON parts;
  };
}
