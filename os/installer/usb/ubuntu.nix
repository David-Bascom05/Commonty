# Ubuntu's signed boot chain for the Commonty USB (docs/design/device-backups.md,
# Booting it and Secure Boot): the Microsoft-signed shim, Canonical's signed
# GRUB and kernel, and the kernel's own signed modules, from Ubuntu 26.04's
# archive at fixed versions and hashes. Launchpad's address stays after the
# archive drops a superseded kernel. Nothing here is rebuilt or changed: a
# changed byte would break the signatures.
{
  lib,
  stdenvNoCC,
  fetchurl,
  dpkg,
  kmod,
}:
let
  abi = "7.0.0-48-generic";
  deb =
    pool: file: sha256:
    fetchurl {
      urls = [
        "https://archive.ubuntu.com/ubuntu/pool/main/${pool}/${file}"
        "https://launchpad.net/ubuntu/+archive/primary/+files/${file}"
      ];
      inherit sha256;
    };
  debs = {
    shim = deb "s/shim-signed" "shim-signed_1.59+15.8-0ubuntu2_amd64.deb" "f8ed71ce2d91a304b6d5eb84997f846f331b554578bc02dbfe78e13ad8ac81a9";
    grub = deb "g/grub2-signed" "grub-efi-amd64-signed_1.215+2.14-2ubuntu1_amd64.deb" "603fe7db065634780d9576bab48fce8143a0451697c5be75a6cdb1f6a5e39188";
    image = deb "l/linux-signed" "linux-image-${abi}_7.0.0-48.48_amd64.deb" "2dbea377706d1344c0bd9e98d094356e9698311bdc4d7b0aa457b42417e7d109";
    modules = deb "l/linux" "linux-modules-${abi}_7.0.0-48.48_amd64.deb" "0f87d62c2a7204e4e27e7b7f7a3915d39b920fc1fac145fc315564b2d3a0f39b";
    zfs = deb "l/linux-main-signed" "linux-main-modules-zfs-${abi}_7.0.0-48.48_amd64.deb" "93ed365d4ded9f38876e6c6f423f0f182d720788bb5b5e8e09e83b9b3405c1f5";
  };

  # shim as \EFI\BOOT\BOOTX64.EFI (signed by Microsoft's UEFI CA 2011), its
  # MOK manager beside it, and GRUB signed by Canonical. Not fbx64.efi: shim
  # would run it from a removable disk and write boot entries
  boot = stdenvNoCC.mkDerivation {
    name = "ubuntu-signed-boot";
    nativeBuildInputs = [ dpkg ];
    buildCommand = ''
      dpkg-deb -x ${debs.shim} x
      dpkg-deb -x ${debs.grub} x
      mkdir $out
      cp x/usr/lib/shim/shimx64.efi.signed.latest $out/BOOTX64.EFI
      cp x/usr/lib/shim/mmx64.efi $out/mmx64.efi
      cp x/usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed $out/grubx64.efi
    '';
  };

  configfile = stdenvNoCC.mkDerivation {
    name = "linux-ubuntu-config";
    nativeBuildInputs = [ dpkg ];
    buildCommand = "dpkg-deb --fsys-tarfile ${debs.modules} | tar -xO ./boot/config-${abi} > $out";
  };

  # The kernel and its modules laid out as NixOS reads a kernel package:
  # bzImage, and lib/modules/<version> with its index made here. The
  # modules keep their signatures (lockdown refuses unsigned ones)
  kernelWith =
    {
      randstructSeed ? "",
      kernelPatches ? [ ],
      features ? { },
    }:
    assert kernelPatches == [ ];
    stdenvNoCC.mkDerivation {
      pname = "linux-ubuntu-signed";
      version = "7.0.0-48.48";
      nativeBuildInputs = [
        dpkg
        kmod
      ];
      buildCommand = ''
        for d in ${debs.image} ${debs.modules} ${debs.zfs}; do dpkg-deb -x $d x; done
        mkdir -p $out/lib/modules
        cp x/boot/vmlinuz-${abi} $out/bzImage
        if [ -d x/usr/lib/modules/${abi} ]; then m=x/usr/lib/modules/${abi}; else m=x/lib/modules/${abi}; fi
        cp -r $m $out/lib/modules/${abi}
        depmod -b $out ${abi}
        test -s $out/lib/modules/${abi}/modules.dep
      '';
      passthru = {
        version = "7.0.0";
        modDirVersion = abi;
        inherit configfile;
        inherit features;
        kernelAtLeast = lib.versionAtLeast "7.0.0";
        kernelOlder = lib.versionOlder "7.0.0";
        isZen = false;
        isHardened = false;
        isLibre = false;
        # a distribution's whole kernel: every option NixOS asks about is on
        config = {
          isYes = _: true;
          isEnabled = _: true;
          isSet = _: true;
          isModule = _: false;
          isNo = _: false;
          getValue = _: null;
        };
      };
    };
in
{
  inherit abi boot debs;
  kernel = lib.makeOverridable kernelWith { };
}
