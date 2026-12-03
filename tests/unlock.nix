{ inputs, self }:
{ pkgs, ... }:
let
  installed = import ./lib/enrolled.nix { inherit inputs self pkgs; };
in
{
  inherit (installed) nodes;
  passthru.scriptEnv = installed.scriptEnv // {
    recoveryKey = "${./unlock/recovery-key.txt}";
  };
}
