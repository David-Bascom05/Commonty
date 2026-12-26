# A computer's image on a distribution's own cloud image (docs/design/images.md,
# The format: the last layer is Commonty's). The cloud image already has
# cloud-init and sshd, set up by the computer's first-boot seed
# (core/compute/box/src/seed.rs: the owner's login and keys, public DNS, its
# NICs, /home on the second disk). Put in here, so that the first boot fetches
# nothing: the guest agent, and the line at login when the image has a newer
# version. Built without the internet, from pinned files alone.
#   base   the distribution's disk (qcow2)
#   mount  its root file system, as mount takes it
#   debs   the guest agent and what it needs, where the base has none
#   setup  what else this one needs, with the disk at /mnt
{ pkgs, lib, os, base, mount, debs ? [ ], setup ? "" }:
let
  # Fedora's root is btrfs
  vm = pkgs.vmTools.override {
    rootModules = [ "virtio_pci" "virtio_blk" "virtio_balloon" "virtio_rng" "ext4" "btrfs" "virtiofs" "crc32c" ];
  };
in
vm.runInLinuxVM (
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
      mount ${mount} /mnt
      in_root() { chroot /mnt /usr/bin/env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin DEBIAN_FRONTEND=noninteractive "$@"; }
      ${lib.optionalString (debs != [ ]) ''
        mkdir /mnt/run/debs
        cp ${lib.concatStringsSep " " debs} /mnt/run/debs/
        # the package starts nothing here: no systemd runs in a chroot
        in_root sh -c 'dpkg -i /run/debs/*.deb'
        in_root dpkg --audit
        find /mnt/run/debs -delete
        # what a computer makes for itself on its first boot
        : > /mnt/etc/machine-id
      ''}
      for has in qemu-ga sshd cloud-init growpart; do
        in_root sh -c "command -v $has" || { echo "the image has no $has"; exit 1; }
      done
      if find /mnt/etc/ssh -name 'ssh_host_*' | grep .; then echo "the image has host keys of its own"; exit 1; fi
      # /home is the computer's second disk, never a part of this one
      sed '\,^[^#[:space:]]*[[:space:]]*/home[[:space:]],d' /mnt/etc/fstab > fstab
      cat fstab > /mnt/etc/fstab
      install -m644 ${./notice.sh} /mnt/etc/profile.d/commonty-image.sh
      ${setup}
      umount /mnt
    ''
)
