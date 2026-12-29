# AI on the owner's own box (docs/design/ai.md, A box of your own): two
# services from one program. `commonty-ai` answers a chat by the box's model:
# it has no network, writes nothing, and what it holds is never swapped or
# dumped. `commonty-ai-files` fetches the model when the owner asks for it,
# and is never given a chat. Only the storage service reaches their sockets;
# it lets in only devices of the box's owner (core/storage/net/src/ai.rs).
# Neither runs until the owner turns AI on in the app: the storage service
# then keeps a mark, which starts them, and they end when it is gone. No
# release makes the mark.
# Whatever else the box does comes first: the smallest share of its
# processor and disks, and the first to go when memory is short.
{ config, lib, pkgs, ... }:
let
  cfg = config.commonty.ai;
  owner = "/run/commonty-ai-owner";
  switch = "${cfg.dir}-switch";
  mark = "${switch}/on";
  common = {
    Group = "commonty-ai";
    Slice = lib.mkForce "ai.slice";
    MemorySwapMax = 0;
    LimitCORE = 0;
    TasksMax = 256;
    ProtectSystem = "strict";
    ProtectHome = true;
    PrivateTmp = true;
    PrivateDevices = true;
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
    LockPersonality = true;
    MemoryDenyWriteExecute = true;
    SystemCallArchitectures = "native";
    SystemCallFilter = [ "@system-service" "~@privileged" ];
  };
  program = lib.getExe cfg.package;
in
{
  options.commonty.ai = {
    enable = lib.mkEnableOption "the owner turning AI on for this box, from the app";
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../../../core/ai/package.nix { box = true; };
    };
    dir = lib.mkOption {
      type = lib.types.str;
      default = "/data/ai";
      description = "Where the model is kept.";
    };
  };
  config = lib.mkIf (cfg.enable && config.commonty.storage.enable) {
    users.users = lib.genAttrs [ "commonty-ai" "commonty-ai-files" ] (_: {
      isSystemUser = true;
      group = "commonty-ai";
    });
    users.groups.commonty-ai = { };
    systemd.tmpfiles.rules = [
      "d ${cfg.dir} 0750 commonty-ai-files commonty-ai -"
      # the control agent says here whose the box is, to the storage service
      "d ${owner} 2750 root commonty-storage -"
      "d ${switch} 0750 commonty-storage commonty-ai -"
    ];
    commonty.storage.ai = {
      answer = "/run/commonty-ai/answer.sock";
      files = "/run/commonty-ai-files/files.sock";
      owner = "${owner}/space";
      on = mark;
    };
    systemd.services.commonty-storage.serviceConfig = {
      SupplementaryGroups = [ "commonty-ai" ];
      ReadWritePaths = [ switch ];
    };
    systemd.paths = lib.genAttrs [ "commonty-ai" "commonty-ai-files" ] (_: {
      wantedBy = [ "multi-user.target" ];
      unitConfig.RequiresMountsFor = [ cfg.dir ];
      pathConfig.PathExists = mark;
    });
    systemd.services.commonty-control.serviceConfig.ReadWritePaths = lib.mkIf (config.commonty.control.enable or false) [ owner ];
    commonty.shed = lib.genAttrs [ "commonty-ai" "commonty-ai-files" ] (_: {
      cover = "the owner's devices answer with their own model or key";
    });
    # beside the slices of everything else, not within one of them
    systemd.slices.ai = {
      description = "The owner's AI, after everything else the box does";
      sliceConfig = {
        CPUWeight = 5;
        IOWeight = 5;
        MemoryMax = "50%";
        MemorySwapMax = 0;
        ManagedOOMSwap = "kill";
        ManagedOOMMemoryPressure = "kill";
        ManagedOOMMemoryPressureLimit = "40%";
      };
    };
    systemd.services.commonty-ai = {
      description = "The owner's AI: answers";
      after = [ "systemd-tmpfiles-setup.service" ];
      unitConfig = {
        RequiresMountsFor = [ cfg.dir ];
        ConditionPathExists = mark;
      };
      serviceConfig = common // {
        ExecStart = "${program} answer --socket /run/commonty-ai/answer.sock --models ${cfg.dir} --on ${mark}";
        User = "commonty-ai";
        RuntimeDirectory = "commonty-ai";
        RuntimeDirectoryMode = "0750";
        # the socket is the group's to write to
        UMask = "0007";
        OOMScoreAdjust = lib.mkForce 1000;
        PrivateNetwork = true;
        RestrictAddressFamilies = [ "AF_UNIX" ];
        ReadOnlyPaths = [ cfg.dir ];
      };
    };
    systemd.services.commonty-ai-files = {
      description = "The owner's AI: its model";
      after = [ "systemd-tmpfiles-setup.service" "network-online.target" ];
      wants = [ "network-online.target" ];
      unitConfig = {
        RequiresMountsFor = [ cfg.dir ];
        ConditionPathExists = mark;
      };
      serviceConfig = common // {
        ExecStart = "${program} files --socket /run/commonty-ai-files/files.sock --models ${cfg.dir} --on ${mark}";
        User = "commonty-ai-files";
        RuntimeDirectory = "commonty-ai-files";
        RuntimeDirectoryMode = "0750";
        UMask = "0007";
        RestrictAddressFamilies = [ "AF_UNIX" "AF_INET" "AF_INET6" ];
        ReadWritePaths = [ cfg.dir ];
      };
    };
  };
}
