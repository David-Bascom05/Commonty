# The box's model process (docs/design/ai.md, Box inference service, Keeping
# nothing): llama-server, one process holding the box's model, with the
# fixed flags (core/ai/core/src/llama.rs holds the same set and a test holds
# it to the pinned version's --help), on a unix socket only. It keeps
# nothing: no log, no cache on disk or shared across requests, no slot
# files, no network, no swap, no core dumps, and nothing writable but its
# own small runtime folder. The front in front of it is a separate unit.
{ config, lib, pkgs, ... }:
let
  cfg = config.commonty.ai;
  socket = "/run/commonty-ai/llama.sock";
  flags = [
    "--model" (toString cfg.model)
    "--host" socket
    "--offline"
    "--log-disable"
    "--no-ui"
    "--no-slots"
    "--no-ui-mcp-proxy"
    "--no-cache-idle-slots"
    "--no-kv-unified"
    "--no-context-shift"
    "--cont-batching"
    "--jinja"
    "--cache-ram" "0"
    "--parallel" (toString cfg.slots)
    "--ctx-size" (toString (cfg.context * cfg.slots))
    "--n-gpu-layers" (toString cfg.gpuLayers)
    "--timeout" "600"
  ];
in
{
  options.commonty.ai = {
    enable = lib.mkEnableOption "the box's model process for members' AI requests";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.llama-cpp;
      description = "The pinned llama.cpp whose llama-server runs the model.";
    };
    model = lib.mkOption {
      type = lib.types.path;
      description = "The model file, by the signed list's address, on a read-only folder.";
    };
    slots = lib.mkOption {
      type = lib.types.ints.positive;
      default = 4;
      description = "Requests at once, from the box's fit.";
    };
    context = lib.mkOption {
      type = lib.types.ints.positive;
      default = 32768;
      description = "Context tokens for each slot.";
    };
    gpuLayers = lib.mkOption {
      type = lib.types.ints.unsigned;
      default = 999;
      description = "Layers on the GPU (999: all of them).";
    };
    memory = lib.mkOption {
      type = lib.types.str;
      default = "90%";
      description = "The most memory the process may use.";
    };
  };

  config = lib.mkIf cfg.enable {
    users.users.commonty-ai = {
      isSystemUser = true;
      group = "commonty-ai";
      extraGroups = [ "render" "video" ];
    };
    users.groups.commonty-ai = { };
    # nothing else on the box can attach to a process or read its memory
    boot.kernel.sysctl."kernel.yama.ptrace_scope" = 3;
    systemd.services.commonty-ai-llama = {
      description = "The box's model process";
      wantedBy = [ "multi-user.target" ];
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/llama-server ${lib.escapeShellArgs flags}";
        User = "commonty-ai";
        Group = "commonty-ai";
        RuntimeDirectory = "commonty-ai";
        RuntimeDirectoryMode = "0750";
        UMask = "0007";
        Restart = "always";
        RestartSec = "5s";
        # what is asked and answered is never written anywhere
        StandardOutput = "null";
        StandardError = "null";
        LimitCORE = 0;
        MemorySwapMax = 0;
        MemoryMax = cfg.memory;
        PrivateNetwork = true;
        PrivateTmp = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        ReadOnlyPaths = [ (builtins.dirOf (toString cfg.model)) ];
        DevicePolicy = "closed";
        DeviceAllow = [ "/dev/dri rw" "/dev/nvidia0 rw" "/dev/nvidiactl rw" "/dev/nvidia-uvm rw" "/dev/kfd rw" ];
        NoNewPrivileges = true;
        CapabilityBoundingSet = "";
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        ProtectClock = true;
        ProtectHostname = true;
        ProtectProc = "invisible";
        RestrictNamespaces = true;
        RestrictRealtime = true;
        RestrictSUIDSGID = true;
        RestrictAddressFamilies = [ "AF_UNIX" ];
        LockPersonality = true;
        SystemCallArchitectures = "native";
        SystemCallFilter = [ "@system-service" "~@privileged" ];
      };
    };
  };
}
