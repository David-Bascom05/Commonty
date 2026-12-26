# A computer's image on a distribution's own cloud image (docs/design/images.md,
# The format: the last layer is Commonty's). The cloud image already has
# cloud-init and sshd, set up by the computer's first-boot seed
# (core/compute/box/src/seed.rs: the owner's login and keys, public DNS, its
# NICs, /home on the second disk). Put in here, so that the first boot fetches
# nothing: the guest agent, and the line at login when the image has a newer
# version. Built without the internet, from pinned files alone.
#   base   the distribution's disk (qcow2)
#   root   the label of its root file system
#   debs   the guest agent, and what it needs that the base has not
{ pkgs, lib, os, base, root, debs }:
pkgs.vmTools.runInLinuxVM (
  pkgs.runCommand "commonty-compute-images-${os}"
    {
      memSize = 1024;
      nativeBuildInputs = [ pkgs.util-linux ];
      preVM = ''
        diskImage=$PWD/disk.qcow2
        ${pkgs.qemu_kvm}/bin/qemu-img create -q -f qcow2 -F qcow2 -b ${base} $diskImage
      '';
      # one file with nothing behind it: the box copies it (host.rs)
      postVM = ''
        mkdir -p $out
        ${pkgs.qemu_kvm}/bin/qemu-img convert -c -O qcow2 $diskImage $out/${os}.qcow2
      '';
    }
    ''
      mkdir /mnt
      mount -t ext4 "$(findfs LABEL=${root})" /mnt
      mkdir /mnt/run/debs
      cp ${lib.concatStringsSep " " debs} /mnt/run/debs/
      in_root() { chroot /mnt /usr/bin/env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin DEBIAN_FRONTEND=noninteractive "$@"; }
      # the package starts nothing here: no systemd runs in a chroot
      in_root sh -c 'dpkg -i /run/debs/*.deb'
      in_root dpkg --audit
      in_root test -x /usr/sbin/qemu-ga
      in_root test -x /usr/sbin/sshd
      in_root test -x /usr/bin/cloud-init
      find /mnt/run/debs -delete
      install -m644 ${./notice.sh} /mnt/etc/profile.d/commonty-image.sh
      # what a computer makes for itself on its first boot
      : > /mnt/etc/machine-id
      find /mnt/etc/ssh -name 'ssh_host_*' -delete
      umount /mnt
    ''
)
