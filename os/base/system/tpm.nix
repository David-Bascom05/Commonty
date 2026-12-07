# Whatever talks to the TPM does it from the first CPU, one at a time: on
# home2's firmware TPM a command sent from its second core corrupted the
# programs on that core (docs/design/os.md, Unlock)
{
  config,
  lib,
  pkgs,
  ...
}:
let
  first = "0";
  # systemd's own that use it
  systemd = [
    "systemd-tpm2-setup-early"
    "systemd-tpm2-setup"
  ];
  initrd = [ "systemd-tpm2-setup-early" ];
  pinned = {
    serviceConfig.CPUAffinity = first;
  };
in
{
  options.commonty.tpm.run = lib.mkOption {
    type = lib.types.str;
    readOnly = true;
    default = "${pkgs.util-linux}/bin/taskset -c ${first} ${pkgs.util-linux}/bin/flock /run/commonty-tpm.lock";
    description = "Prefix for a command that uses the TPM: on the first CPU, one user at a time.";
  };

  config = {
    systemd.services = lib.genAttrs systemd (_: pinned) // {
      commonty-secrets-key = pinned;
    };
    boot.initrd.systemd.services =
      lib.genAttrs initrd (_: pinned)
      // lib.optionalAttrs (config.commonty.unlock.enable or false) { commonty-unlock = pinned; };
  };
}
