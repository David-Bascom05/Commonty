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
  # and in the early boot, only once the GPU is up (below)
  early = lib.recursiveUpdate pinned { after = [ "systemd-modules-load.service" ]; };
in
{
  options.commonty.tpm.run = lib.mkOption {
    type = lib.types.str;
    readOnly = true;
    default = "${pkgs.util-linux}/bin/taskset -c ${first} ${pkgs.util-linux}/bin/flock /run/commonty-tpm.lock";
    description = "Prefix for a command that uses the TPM: on the first CPU, one user at a time.";
  };

  config = {
    # On AMD's processors with a GPU built in (home2's Ryzen 5 7520U), the
    # firmware TPM corrupts what runs on a core until the GPU driver has
    # brought the GPU up: tpm2_createprimary on CPU 2 crashed again and again
    # with amdgpu not loaded, and never in ~470 runs with it. The early boot
    # uses the TPM to open the disks, so it brings the GPU up first: before
    # anything, with its firmware
    # (modules that are not a whole box, such as the storage service on its
    # own in a test, have no initrdModules)
    boot.initrd.kernelModules = lib.optional (lib.elem "amdgpu" (
      lib.attrByPath [ "commonty" "initrdModules" ] [ ] config
    )) "amdgpu";

    systemd.services = lib.genAttrs systemd (_: pinned) // {
      commonty-secrets-key = pinned;
    };
    boot.initrd.systemd.services =
      lib.genAttrs initrd (_: early)
      // lib.optionalAttrs (config.commonty.unlock.enable or false) { commonty-unlock = early; };
  };
}
