{ inputs, self }:
{ pkgs, ... }:
let
  installed = import ../lib/enrolled.nix {
    inherit inputs self pkgs;
    pcrBank = "sha1";
  };
in
{
  inherit (installed) nodes;
  passthru.scriptEnv = installed.scriptEnv // {
    swtpmSetup = "${pkgs.swtpm}/bin/swtpm_setup";
  };
}
