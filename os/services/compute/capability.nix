# Which boxes host remote computers, and what they give them, from what a
# box reports of itself (fleet/boxes/<box>.json), never set by hand per box.
# KVM the box reports at run time (the controller places only where it
# has it), and the OS images it has built (images.nix)
{ lib }:
rec {
  # an x86 box with the memory for storage, CI and computers beside each other
  hosts = { system, memoryGiB }: system == "x86_64-linux" && memoryGiB >= 12;
  # what computers never get: the base system and the kernel (1.5 GiB),
  # storage with its repair at the least memory it works in (2 GiB,
  # docs/design/storage.md) and the ZFS cache at its floor (0.5 GiB,
  # os/base/system/memory.nix). The same at every size
  keptMemoryGiB = 4;
  # a core is promised at most twice: idle computers and game servers use
  # next to none, and what runs shares the cores by weight, storage first
  coresPromised = 2;
  # everything else. CI jobs take from the same room: the controller places
  # neither on what the other holds, so memory is never promised twice
  capacity = { cpus, memoryGiB }: {
    cpuMillis = 1000 * coresPromised * cpus;
    memoryMiB = 1024 * (memoryGiB - keptMemoryGiB);
  };
  # the image's build: one core, at idle priority, in this much memory
  imageBuildMemoryGiB = 3;
}
