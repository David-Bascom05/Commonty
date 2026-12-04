# Releases taken in order (docs/design/os.md, Update order and reboots): the
# release tests' machines, with the alerts service's own code on the worker
{ inputs, self }:
{ pkgs, lib, ... }@args:
let
  base = import ./releases.nix { inherit inputs self; } args;
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;
  service = pkgs.runCommand "alerts-service" { } ''
    mkdir -p $out/alerts $out/unlock
    cp ${../../workers/alerts/worker.js} $out/alerts/worker.js
    cp ${../../workers/alerts/local.mjs} $out/alerts/local.mjs
    cp ${../../workers/alerts/serve.mjs} $out/alerts/serve.mjs
    cp ${../../workers/unlock/worker.js} $out/unlock/worker.js
  '';
in
base
// {
  nodes = base.nodes // {
    worker = {
      imports = [ base.nodes.worker ];
      # a box that is not a machine here: its reports are made by hand
      environment.systemPackages = [
        pkgs.jq
        pkgs.openssl
      ];
      systemd.services.alerts = {
        wantedBy = [ "multi-user.target" ];
        environment = {
          ADMIN_KEYS = keys.snakeOilEd25519PublicKey;
          OWNERS = builtins.toJSON { admin = "me@example.org"; };
          FROM = "alerts@example.org";
          MAILBOX = "/tmp/mailbox";
          # a quarter of an hour, and half an hour, shortened
          SILENCE = "45";
          SETTLE = "40";
        };
        serviceConfig.ExecStart = "${pkgs.nodejs}/bin/node ${service}/alerts/serve.mjs";
      };
    };
  };
}
