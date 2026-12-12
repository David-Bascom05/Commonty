# Which boxes host remote computers, and what they give them, from what a
# box reports of itself (fleet/boxes/<box>.json), never set by hand per box.
# KVM the box reports at run time (the controller places only where it
# has it), and the OS images it has built (images.nix)
{ lib }:
rec {
  # an x86 box with the memory for storage, CI and computers beside each other
  hosts = { system, memoryGiB }: system == "x86_64-linux" && memoryGiB >= 12;
  # computers get a quarter of its cores and of its memory
  capacity = { cpus, memoryGiB }: {
    cpuMillis = 1000 * lib.max 1 (cpus / 4);
    memoryMiB = 1024 * memoryGiB / 4;
  };
  # the image's build: one core, at idle priority, in this much memory
  imageBuildMemoryGiB = 3;
}
