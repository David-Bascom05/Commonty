# Debian for remote computers: Debian 13's cloud image, and its guest agent
# from Debian's snapshot of the same day.
{ pkgs, lib }:
let
  day = "20261217";
  build = "${day}-2695";
  deb = path: sha256: pkgs.fetchurl {
    url = "https://snapshot.debian.org/archive/debian/${day}T000000Z/pool/main/${path}";
    inherit sha256;
  };
in
import ./cloud.nix {
  inherit pkgs lib;
  os = "debian";
  base = pkgs.fetchurl {
    url = "https://cloud.debian.org/images/cloud/trixie/${build}/debian-13-genericcloud-amd64-${build}.qcow2";
    sha512 = "95353a3ba8480eb3560ccbb6cff82738d9d0fb066cc30fff9ce8d6978468f8cb82d5b935b8f150d3f481f33dba62be6b2236e7a79111e33569762269867a2e42";
  };
  mount = "-t ext4 /dev/vda1";
  # Debian's GRUB draws on a screen, and a computer has none: it hung there
  # before the kernel. The rescue console is the serial port. In GRUB's
  # settings, so a kernel update keeps it
  setup = ''
    printf '%s\n' 'GRUB_TERMINAL_OUTPUT=serial' 'GRUB_GFXPAYLOAD_LINUX=text' > /mnt/etc/default/grub.d/90-commonty.cfg
    # grub-mkconfig names the root by its partition's id, found as udev links it
    mkdir -p /dev/disk/by-partuuid
    id=$(blkid -s PARTUUID -o value /dev/vda1)
    ln -s ../../vda1 /dev/disk/by-partuuid/$id
    for d in dev proc sys; do mount --rbind /$d /mnt/$d; done
    in_root update-grub
    for d in dev proc sys; do umount -l /mnt/$d; done
    grep -q "root=PARTUUID=$id" /mnt/boot/grub/grub.cfg
    if grep -E 'terminal_output.*gfxterm|^[[:space:]]+load_video$' /mnt/boot/grub/grub.cfg; then exit 1; fi
  '';
  debs = [
    (deb "libu/liburing/liburing2_2.9-1_amd64.deb" "4b589c00c7a51172aace2cb2fb3d3ff32daf86c644023126dcfcaa840cc941ea")
    (deb "n/numactl/libnuma1_2.0.19-1_amd64.deb" "e578583f73f8208564e5035b18aa729c441fc7ecb389c666923552e123f4d655")
    (deb "g/glib2.0/libglib2.0-0t64_2.84.4-3~deb13u5_amd64.deb" "e2baf92c57d1db1753e5781a61450d9a01e7833c7bd2dfe87776a6811c11ecc2")
    (deb "q/qemu/qemu-guest-agent_10.0.13+ds-0+deb13u1_amd64.deb" "7d7d6be6a52d6ea21eabdb78f686e4bb886f933171d33f5f3cf3cf2390343abd")
  ];
}
