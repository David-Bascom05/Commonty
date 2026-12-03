# The way in from outside the house (docs/design/os.md, Access): a Cloudflare
# tunnel of this box's own, dialled out from here, that carries SSH and nothing
# else. Its token is in this box's secrets file; `commonty tunnel add` makes it
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty.tunnel;
in
{
  options.commonty.tunnel.package = lib.mkOption {
    type = lib.types.package;
    default = pkgs.cloudflared;
    description = "The tunnel's program. Tests put a stand-in here.";
  };

  config = lib.mkIf (lib.elem "tunnel-token" config.commonty.secretNames) {
    sops.secrets.tunnel-token = { };
    systemd.services.commonty-tunnel = {
      description = "The tunnel SSH comes in through from outside";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [
        "network-online.target"
        "sshd.service"
      ];
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} tunnel --no-autoupdate run --token-file %d/token";
        LoadCredential = "token:${config.sops.secrets.tunnel-token.path}";
        DynamicUser = true;
        Restart = "always";
        RestartSec = 10;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        NoNewPrivileges = true;
      };
    };
  };
}
