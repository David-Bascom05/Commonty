# Firmware checks with guidance (docs/design/os.md, Installation): whether the
# machine's maker has newer firmware, looked for once the installer is on the
# network and shown on its screen. Never on a box: a firmware update there
# changes what the TPM measured (os/base/system/boot.nix)
{ pkgs, lib, ... }:
let
  check = pkgs.writeShellApplication {
    name = "commonty-firmware";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.fwupd
      pkgs.jq
      pkgs.util-linux
    ];
    text = builtins.readFile ./firmware.sh;
  };
in
{
  services.fwupd.enable = true;

  environment.etc."issue.d/commonty-firmware.issue".source = "/run/commonty-firmware.issue";

  systemd.services.commonty-firmware = {
    description = "Look for newer firmware for this machine";
    wantedBy = [ "multi-user.target" ];
    wants = [ "network-online.target" ];
    after = [
      "network-online.target"
      "fwupd.service"
    ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      ExecStart = lib.getExe check;
    };
  };
}
