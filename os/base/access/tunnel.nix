# The way in from outside the house (docs/design/os.md, Access): a Cloudflare
# tunnel of this box's own, dialled out from here, that carries SSH behind an
# Access login, and the box's own origin for the services the control Worker
# places on it (git-<box>.<domain>, public git). Its token is in this box's
# secrets file; `commonty tunnel add` makes it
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
  options.commonty.tunnel = {
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.cloudflared;
      description = "The tunnel's program. Tests put a stand-in here.";
    };
    enable = lib.mkOption {
      type = lib.types.bool;
      default = lib.elem "tunnel-token" config.commonty.secretNames;
      defaultText = lib.literalMD "whether the box's secrets hold a tunnel token";
      readOnly = true;
      description = "Whether this box has a tunnel: its secrets hold a token for one.";
    };
    metrics = lib.mkOption {
      type = lib.types.str;
      default = "127.0.0.1:20241";
      description = "Where, on this box only, the tunnel says whether it is connected (/ready). The update and the report ask it.";
    };
  };

  config = lib.mkIf cfg.enable {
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
        ExecStart = "${lib.getExe cfg.package} tunnel --no-autoupdate --metrics ${cfg.metrics} run --token-file %d/token";
        LoadCredential = "token:${config.sops.secrets.tunnel-token.path}";
        DynamicUser = true;
        Restart = "always";
        RestartSec = 10;
        # the core: last for the kernel to kill, and kept from systemd-oomd
        # (os/base/system/memory.nix)
        OOMScoreAdjust = -900;
        ManagedOOMPreference = "avoid";
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        NoNewPrivileges = true;
      };
    };
  };
}
