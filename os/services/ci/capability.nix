# What a box gives CI, from what it reports of itself (fleet/boxes/<box>.json)
# rather than set by hand per box
{ lib }:
rec {
  # the most one job may write (its disk is a thin overlay on the image)
  jobScratchGiB = 64;
  # the lean Windows image's build: a 6.5 GiB Windows VM
  windowsLeanBuildGiB = 7;
  # a box that can run Windows VMs builds the lean image (David's decision,
  # 2026-12-11): an x86 box with the memory for its build and 4 GiB for
  # itself beside it. KVM, VMX or SVM and the licence in its firmware (MSDM)
  # the build checks on the box itself (images.nix); placing a Windows job
  # needs the licence again (core/control/worker, windows-licence)
  windowsLean = { system, memoryGiB }:
    system == "x86_64-linux" && memoryGiB >= windowsLeanBuildGiB + 4;
  # image builds take a quarter of the box's memory, 3 to 8 GiB, and what
  # the lean Windows image needs where the box builds it
  buildMemoryGiB = { memoryGiB, windowsLean }:
    lib.max (lib.min 8 (lib.max 3 (memoryGiB / 4))) (if windowsLean then windowsLeanBuildGiB else 0);
}
