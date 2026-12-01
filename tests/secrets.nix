{ ... }:
{ pkgs, ... }:
let
  box = {
    imports = [
      ../nix/modules/options.nix
      ../nix/modules/access.nix
      ../nix/modules/secrets.nix
    ];
    commonty.fleet.adminKeys = [
      "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
    ];
    # a real box has its file in its release; here it is written while it runs
    commonty.secretsFile = "/var/lib/test/secrets.yaml";
    sops.validateSopsFiles = false;
    virtualisation.tpm.enable = true;
  };
in
{
  nodes = {
    first = box;
    second = box;
    admin.environment.systemPackages = [
      pkgs.age
      pkgs.age-plugin-tpm
      pkgs.mkpasswd
      pkgs.sops
    ];
  };
}
