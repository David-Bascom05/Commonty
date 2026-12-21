# The stick's bytes: one GPT disk with one EFI system partition (FAT32)
# holding Ubuntu's signed shim and GRUB at the fallback path, GRUB's
# configuration, Ubuntu's signed kernel, our initrd and the system's store as
# one squashfs. Fixed ids and times, so a build is the same bytes each time.
{
  lib,
  runCommand,
  dosfstools,
  mtools,
  util-linux,
  writeText,
  ubuntu,
  label,
  toplevel,
  initrd,
  kernelParams,
  squashfs,
}:
let
  # the same place under every name GRUB looks: its own prefix, the
  # removable path, and the CD layout's
  grubCfg = writeText "grub.cfg" ''
    set timeout=0
    search --no-floppy --file --set=root /commonty-usb
    linux /boot/vmlinuz init=${toplevel}/init ${lib.concatStringsSep " " kernelParams}
    initrd /boot/initrd
    boot
  '';
in
runCommand "commonty-usb"
  {
    nativeBuildInputs = [
      dosfstools
      mtools
      util-linux
    ];
    passthru = { inherit toplevel squashfs; };
  }
  ''
    mkdir -p files/EFI/BOOT files/EFI/ubuntu files/boot/grub files/.disk
    cp ${ubuntu.boot}/BOOTX64.EFI ${ubuntu.boot}/mmx64.efi ${ubuntu.boot}/grubx64.efi files/EFI/BOOT/
    for d in EFI/BOOT EFI/ubuntu boot/grub; do cp ${grubCfg} files/$d/grub.cfg; done
    echo "Commonty USB" > files/.disk/info
    echo "${toplevel}" > files/commonty-usb
    cp ${ubuntu.kernel}/bzImage files/boot/vmlinuz
    cp ${initrd} files/boot/initrd
    cp ${squashfs} files/nix-store.squashfs
    find files -exec touch -h -d @315619200 {} +

    # the partition: what it holds and a tenth more, in whole MiB
    used=$(du -s --block-size=1M --apparent-size files | cut -f1)
    part=$(( used + used / 10 + 64 ))
    truncate -s ''${part}M part.img
    mkfs.vfat -F 32 -n ${label} -i 434F4D4D --invariant part.img
    export MTOOLS_SKIP_CHECK=1 SOURCE_DATE_EPOCH=315619200
    (cd files && for d in $(find . -mindepth 1 -type d | sort); do mmd -i ../part.img "::''${d#./}"; done)
    (cd files && for f in $(find . -type f | sort); do mcopy -m -i ../part.img "$f" "::''${f#./}"; done)

    # the disk: 1 MiB before the partition, 1 MiB after it for GPT's copy
    mkdir $out
    truncate -s $(( part + 2 ))M $out/commonty-usb.img
    sfdisk --no-reread --no-tell-kernel $out/commonty-usb.img <<EOF
    label: gpt
    label-id: 434F4D4D-4F4E-5459-5553-420000000001
    first-lba: 2048
    start=2048, size=$(( part * 2048 )), type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, uuid=434F4D4D-4F4E-5459-5553-420000000002, name="Commonty USB"
    EOF
    dd if=part.img of=$out/commonty-usb.img bs=1M seek=1 conv=notrunc status=none
    sha256sum $out/commonty-usb.img | cut -d' ' -f1 > $out/commonty-usb.img.sha256
  ''
