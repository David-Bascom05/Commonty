# The Commonty image (`runs-on: commonty`): the NixOS guest plus what this
# repository's own workflows build with: Nix with flakes, the Rust toolchain,
# Node and Python, and the native libraries the app needs. Built like the
# NixOS guest (../image.nix), from this repository, so a member's fork gets
# the same image from its own definition.
{ pkgs, lib, ... }:
{
  imports = [ ../guest.nix ];
  nix.settings = {
    experimental-features = [ "nix-command" "flakes" ];
    sandbox = true;
    max-jobs = "auto";
  };
  environment.systemPackages = with pkgs; [
    cargo rustc clippy rustfmt gcc pkg-config openssl
    nodejs python3 jq gnumake cmake
    webkitgtk_4_1 gtk3 librsvg libayatana-appindicator
  ];
  # the job's disk is its own and thrown away; the store may grow there
  boot.growPartition = true;
}
