{ ... }:
{ pkgs, ... }:
let
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;
in
{
  nodes = {
    box = {
      imports = [
        ../nix/modules/options.nix
        ../nix/modules/base.nix
        ../nix/modules/access.nix
      ];
      commonty.fleet.adminKeys = [ keys.snakeOilEd25519PublicKey ];
      # something listening that no one declared a port for
      systemd.services.undeclared = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.ExecStart = "${pkgs.python3}/bin/python3 -m http.server 8080";
      };
    };
    laptop.environment.etc."admin-key" = {
      source = keys.snakeOilEd25519PrivateKey;
      mode = "0400";
    };
  };
}
