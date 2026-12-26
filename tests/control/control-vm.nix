# Real existing Git service and real control agent, recovering a previously
# authorized durable plan while the controller is unreachable. Signed exchange
# and fallback transitions are exercised separately by the Rust integration test.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  agent = self.packages.${pkgs.stdenv.hostPlatform.system}.control-agent;
  # the agent of the release before, which a box may boot back into
  older = pkgs.callPackage "${inputs.released}/core/control/package.nix" { };
in
{
  imports = [ (import ../git/git-vm.nix { inherit inputs self; }) ];
  name = lib.mkForce "control-vm";
  nodes.box = {
    environment.systemPackages = [
      agent
      pkgs.python3
    ];
    environment.etc.older-agent.source = lib.getExe older;
    systemd.services.commonty-control = {
      path = [ pkgs.systemd ];
      serviceConfig = {
        ExecStart = "${lib.getExe agent} run /var/lib/control/config.json /var/lib/control/journal.json /var/lib/control/key";
        Restart = "on-failure";
        RestartSec = 30;
      };
    };
  };
}
