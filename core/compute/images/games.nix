# A game server's image (docs/design/games.md, Shape): the game guest
# (core/games/guest.nix: the runner, the runtimes eggs reach for) on what
# every computer's image has (computer.nix). Nobody logs in: no sshd, no
# user from the seed. The runner's state and /home/container are on /home,
# so a rebuild keeps the server's files and its backups; the box reaches
# the runner on the game channel (/dev/virtio-ports/commonty.game.0).
{ lib, ... }:
{
  imports = [
    ./computer.nix
    ../../games/guest.nix
  ];
  # the guest's own: DHCP on every NIC would ask on the private networks'
  # too, whose addresses the seed sets
  networking.useDHCP = lib.mkForce false;
  # the seed names the machine
  networking.hostName = lib.mkForce "";
  services.openssh.enable = lib.mkForce false;
  # /home before local-fs.target, so the guest's folders are made on it
  # (tmpfiles) before the runner starts: a game server always has the disk.
  # The whole list, as it replaces computer.nix's: made the first time, grown
  # with its disk, and no `nofail`
  fileSystems."/home".options = lib.mkForce [
    "x-systemd.makefs"
    "x-systemd.growfs"
    "x-systemd.device-timeout=30s"
  ];
}
