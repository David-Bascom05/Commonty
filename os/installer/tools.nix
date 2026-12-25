# The disk tools the installer and the Commonty USB drive (approved as a set,
# docs/design/device-backups.md, Dependencies). ZFS comes with each system's
# own ZFS setting
{ pkgs, ... }:
{
  environment.systemPackages = with pkgs; [
    cryptsetup
    gptfdisk
    efibootmgr
    e2fsprogs
    xfsprogs
    btrfs-progs
    dosfstools
    ntfs3g
  ];
}
