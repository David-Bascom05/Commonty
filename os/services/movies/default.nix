# Converting videos for Movies (docs/design/movies.md, Playing): the
# converter service runs ffmpeg on what the piece server hands it, one
# conversion per connection on its socket. It holds no key and reads no
# storage; it runs as its own user with a read-only system, no home, no
# devices but the GPU's render node, loopback only, and a memory and
# processor cap. Each conversion's ffmpeg runs as a user id of `uids` no
# other running conversion has, with no groups and no way back to
# privilege, so one owner's hostile file cannot reach another's conversion
# (its process, memory or session). Only the piece server's user reaches
# the socket.
{ config, lib, pkgs, ... }:
let
  cfg = config.commonty.movies;
  socket = "/run/commonty-movies/convert.sock";
in
{
  options.commonty.movies = {
    enable = lib.mkEnableOption "converting videos for the box's owners";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/movies/package.nix { converter = true; };
    };
    ffmpeg = lib.mkOption {
      type = lib.types.str;
      default = "${pkgs.ffmpeg-headless}/bin/ffmpeg";
      description = "The ffmpeg each conversion runs (a test hands it a stand-in).";
    };
    uids = lib.mkOption {
      type = lib.types.str;
      default = "61500-61563";
      description = "The user ids conversions run as, one each at a time (no account has them).";
    };
    encoder = lib.mkOption {
      type = lib.types.enum [ "software" "vaapi" "nvenc" "qsv" ];
      default = "software";
      description = "The encoder ffmpeg uses: software (libx264) on every box, or the box's GPU.";
    };
    memory = lib.mkOption {
      type = lib.types.str;
      default = "4G";
      description = "The most memory every conversion at once may use.";
    };
    cpu = lib.mkOption {
      type = lib.types.str;
      default = "200%";
      description = "The most processor time every conversion at once may use.";
    };
  };
  config = lib.mkIf (cfg.enable && config.commonty.storage.enable) {
    users.users.commonty-movies = {
      isSystemUser = true;
      group = "commonty-movies";
    };
    users.groups.commonty-movies = { };
    commonty.storage.convertSocket = socket;
    systemd.services.commonty-storage.serviceConfig.SupplementaryGroups = [ "commonty-movies" ];
    systemd.services.commonty-movies = {
      description = "Converting videos for Movies";
      wantedBy = [ "multi-user.target" ];
      before = [ "commonty-storage.service" ];
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} serve --socket ${socket} --uids ${cfg.uids} --ffmpeg ${cfg.ffmpeg} --encoder ${cfg.encoder}";
        User = "commonty-movies";
        Group = "commonty-movies";
        RuntimeDirectory = "commonty-movies";
        RuntimeDirectoryMode = "0750";
        UMask = "0007";
        Restart = "always";
        RestartSec = "5s";
        MemoryMax = cfg.memory;
        MemorySwapMax = 0;
        CPUQuota = cfg.cpu;
        Nice = 10;
        TasksMax = 256;
        LimitCORE = 0;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        PrivateDevices = cfg.encoder == "software";
        DevicePolicy = "closed";
        DeviceAllow = lib.optionals (cfg.encoder != "software") [ "/dev/dri rw" "/dev/nvidia0 rw" "/dev/nvidiactl rw" "/dev/nvidia-uvm rw" ];
        SupplementaryGroups = lib.optionals (cfg.encoder != "software") [ "render" "video" ];
        NoNewPrivileges = true;
        # to give each conversion its own user id, and to stop it
        CapabilityBoundingSet = [ "CAP_SETUID" "CAP_SETGID" "CAP_KILL" ];
        AmbientCapabilities = [ "CAP_SETUID" "CAP_SETGID" "CAP_KILL" ];
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        ProtectClock = true;
        ProtectHostname = true;
        # serve.rs checks a connection's user id in /proc/net; each
        # conversion sees no other's processes
        ProtectProc = "invisible";
        RestrictNamespaces = true;
        RestrictRealtime = true;
        RestrictSUIDSGID = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        SystemCallArchitectures = "native";
        # ffmpeg's limits are set before it starts (setrlimit, nice: @resources)
        # capset: each conversion drops every capability (it may only drop)
        SystemCallFilter = [ "@system-service" "~@privileged" "@setuid" "capset" ];
        # ffmpeg reads the video from a session on 127.0.0.1; nothing else
        RestrictAddressFamilies = [ "AF_UNIX" "AF_INET" "AF_INET6" ];
        IPAddressDeny = "any";
        IPAddressAllow = "localhost";
      };
    };
  };
}
