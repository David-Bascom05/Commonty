{ inputs, self }:
{ pkgs, ... }:
let
  installed = import ./lib/installed.nix {
    inherit inputs self pkgs;
    unlock = true;
  };
in
{
  inherit (installed) nodes;
  passthru.scriptEnv = installed.scriptEnv // {
    recoveryKey = "${./unlock/recovery-key.txt}";
  };
}
