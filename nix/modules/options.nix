{ lib, ... }:
{
  options.commonty.fleet = {
    adminKeys = lib.mkOption {
      type = lib.types.nonEmptyListOf lib.types.str;
      description = "SSH public keys that log in as admin: the laptop's TPM key and the offline spare.";
    };
  };
}
