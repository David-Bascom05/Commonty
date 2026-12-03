{ inputs, self }:
{ pkgs, ... }:
let
  installed = import ../lib/installed.nix { inherit inputs self pkgs; };
in
{
  inherit (installed) nodes;
  passthru.scriptEnv = installed.scriptEnv;
}
