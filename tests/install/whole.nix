{ inputs, self }:
{ pkgs, ... }:
let
  installed = import ../lib/enrolled.nix { inherit inputs self pkgs; };
  # a ticket for tests alone
  ticket = builtins.hashString "sha256" "commonty test ticket";
in
{
  nodes = installed.nodes // {
    # where the fleet's repository is checked out
    laptop = {
      imports = [ installed.nodes.laptop ];
      environment.systemPackages = [ pkgs.git ];
    };
    # booted from a stick carrying the ticket
    installer = {
      imports = [
        installed.nodes.installer
        ../../nix/installer/proof.nix
      ];
      commonty.ticketFile = "${pkgs.writeText "ticket" ticket}";
    };
  };
  passthru.scriptEnv = installed.scriptEnv // {
    inherit ticket;
  };
}
