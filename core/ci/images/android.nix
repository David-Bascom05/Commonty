# The Android emulator image (`runs-on: android`): the NixOS guest with the
# Android SDK's emulator, a system image and platform tools; KVM nested in
# the job's VM (the box's KVM, passed through by the executor). Real phones
# plugged into a member's machine are that member's own jobs only (images.rs).
{ pkgs, lib, ... }:
let
  android = pkgs.androidenv.composeAndroidPackages {
    platformVersions = [ "35" ];
    systemImageTypes = [ "google_apis" ];
    abiVersions = [ "x86_64" ];
    includeEmulator = true;
    includeSystemImages = true;
  };
in
{
  imports = [ ../guest.nix ];
  # the SDK is unfree; this image carries nothing else that is
  nixpkgs.config.allowUnfree = true;
  nixpkgs.config.android_sdk.accept_license = true;
  environment.systemPackages = [ android.androidsdk pkgs.jdk17 ];
  environment.variables.ANDROID_SDK_ROOT = "${android.androidsdk}/libexec/android-sdk";
  boot.kernelModules = [ "kvm-intel" "kvm-amd" ];
}
