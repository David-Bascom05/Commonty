# Fedora for remote computers: Fedora 45's cloud image as released, which has
# the guest agent.
{ pkgs, lib }:
import ./cloud.nix {
  inherit pkgs lib;
  os = "fedora";
  base = pkgs.fetchurl {
    # the release's own place, then the build it was made by: the same file
    urls = [
      "https://dl.fedoraproject.org/pub/fedora/linux/releases/45/Cloud/x86_64/images/Fedora-Cloud-Base-Generic-45-1.4.x86_64.qcow2"
      "https://kojipkgs.fedoraproject.org/compose/45/Fedora-45-20261028.1/compose/Cloud/x86_64/images/Fedora-Cloud-Base-Generic-45-1.4.x86_64.qcow2"
    ];
    sha256 = "50bdc5e70f6a24f540932d15411c1c6ae9fcfa40fb990d876d83c5cc823b2ad0";
  };
  mount = "-t btrfs -o subvol=root LABEL=fedora";
  # The seed's NICs need networkd here. By way of NetworkManager cloud-init loses
  # that the internet's DNS is not DHCP's (QEMU's relay, which the box
  # refuses), and that a private network's NIC has no DHCP. The internet's
  # NIC is set ahead of cloud-init's file, as on NixOS (computer.nix)
  setup = ''
    cat > /mnt/etc/cloud/cloud.cfg.d/90-commonty.cfg <<EOF
    system_info:
      network:
        renderers: [networkd]
    EOF
    mkdir -p /mnt/etc/systemd/network /mnt/etc/systemd/system-preset
    cat > /mnt/etc/systemd/network/05-commonty-wan.network <<EOF
    [Match]
    MACAddress=52:54:00:00:00:01
    [Network]
    DHCP=ipv4
    [DHCPv4]
    UseDNS=false
    EOF
    # a preset, as the first boot sets every unit to its own
    cat > /mnt/etc/systemd/system-preset/00-commonty.preset <<EOF
    disable NetworkManager.service
    disable NetworkManager-wait-online.service
    disable NetworkManager-dispatcher.service
    enable systemd-networkd.service
    enable systemd-networkd-wait-online.service
    EOF
    in_root systemctl preset NetworkManager.service NetworkManager-wait-online.service \
      NetworkManager-dispatcher.service systemd-networkd.service systemd-networkd-wait-online.service
    # the labels of what was written here
    in_root setfiles -F /etc/selinux/targeted/contexts/files/file_contexts /etc
  '';
}
