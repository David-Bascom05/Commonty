# Ubuntu for remote computers: Canonical's Ubuntu 24.04 cloud image and the
# package snapshot, both as CI's full Ubuntu image pins them
# (core/ci/images/ubuntu-full/source.json), so the two move together.
{ pkgs, lib }:
let
  source = lib.importJSON ../../ci/images/ubuntu-full/source.json;
  fetch = pkgs.callPackage ../../ci/images/ubuntu-fetch.nix { };
  # noble-updates at that snapshot: a snapshot moved past one of these is a
  # new hash here, and until then the same file is fetched
  deb = path: sha256: fetch {
    url = "https://snapshot.ubuntu.com/ubuntu/${source.apt_snapshot}/pool/${path}";
    inherit sha256;
  };
in
import ./cloud.nix {
  inherit pkgs lib;
  os = "ubuntu";
  base = pkgs.fetchurl { inherit (source.base) url hash; };
  mount = "-t ext4 LABEL=cloudimg-rootfs";
  debs = [
    (deb "main/libu/liburing/liburing2_2.5-1build1_amd64.deb" "c2aef62accee92a06263c3ad4ef46132c13e409b54296c44792a20491830a7b0")
    (deb "universe/q/qemu/qemu-guest-agent_8.2.2+ds-0ubuntu1.20_amd64.deb" "75d80869997ee7dbaed34778de506eee3ae25875088f9ac67eaac113b01f9db2")
  ];
}
