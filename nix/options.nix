# What a box is given: the fleet's settings (fleet.json), and what its install
# found out about the machine (boxes/<name>.json)
{ config, lib, ... }:
{
  options.commonty.initrdModules = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ ];
    description = "Drivers this box needs before its disks are open: storage and the wired network.";
  };
  config.boot.initrd.availableKernelModules = config.commonty.initrdModules;

  options.commonty.fleet = {
    releaseSources = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Where releases are published: the fleet's own git first, then a second place.";
    };
    releaseCaches = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Binary caches the released systems come from.";
    };
    releaseKeys = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "SSH public keys a release may be signed with: the admin's and the offline spare.";
    };
    unlockUrl = lib.mkOption {
      type = lib.types.str;
      description = "Where the service keeping each box's second half of its disk key answers.";
    };
    sshDomain = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Where boxes are reached from outside: ssh-<box>.<this>, through its tunnel.";
    };
    alertsUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Where boxes report how they are. null: nowhere.";
    };
    secretsEditors = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "The admin's age recipients, which can open every box's secrets file.";
    };
    recoveryRecipient = lib.mkOption {
      type = lib.types.str;
      description = "The recovery key's public half (age1...): every box's disk key is kept encrypted to it.";
    };
    storageOwner = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]{64}");
      default = null;
      description = "The owner's storage key, whose files the boxes keep (commonty storage deploy).";
    };
    storageUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The storage service: relay, repair leases, spot checks.";
    };
    storageWorkerKey = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]{64}");
      default = null;
      description = "The storage service's public key, which signs repair receipts and spot checks.";
    };
    adminKeys = lib.mkOption {
      type = lib.types.nonEmptyListOf lib.types.str;
      description = "SSH public keys that log in as admin: the laptop's TPM key and the offline spare.";
    };
  };
}
