{ ... }:
{ pkgs, ... }:
let
  box = {
    imports = [
      ../../os/base/options.nix
      ../../os/base/access/access.nix
      ../../os/base/access/secrets.nix
      ../../os/base/access/tunnel.nix
    ];
    commonty.fleet.adminKeys = [
      "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
    ];
    # a real box has its file in its release; here it is written while it runs
    commonty.secretsFile = "/var/lib/test/secrets.yaml";
    commonty.secretNames = [
      "console-password-hash"
      "tunnel-token"
    ];
    # says what token it was given, in its log, instead of dialling Cloudflare
    commonty.tunnel.package = pkgs.writeShellScriptBin "cloudflared" ''
      while [ $# -gt 0 ]; do
        if [ "$1" = --token-file ]; then echo "given: $(cat "$2")"; fi
        shift
      done
      exec sleep infinity
    '';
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
