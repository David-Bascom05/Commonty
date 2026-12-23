# Which boxes host remote computers, and what they give them, from what a
# box reports of itself (fleet/boxes/<box>.json), never set by hand per box.
# KVM the box reports at run time (the controller places only where it
# has it), and the OS images it has built (images.nix)
{ lib }:
rec {
  # an x86 box with the memory for storage, CI and computers beside each other
  hosts = { system, memoryGiB }: system == "x86_64-linux" && memoryGiB >= 12;
  # what storage and the system keep of the memory, whatever the box's size
  # (a guest's memory is really taken)
  keptMemoryGiB = 6;
  # computers get three quarters of its cores and of its memory, less if
  # that would leave under keptMemoryGiB. CI jobs share this room: the
  # controller places neither on what the other holds (core/control/worker)
  capacity = { cpus, memoryGiB }: {
    # whole cores, so at least a quarter of them always stays free
    cpuMillis = lib.max 750 (1000 * (cpus * 3 / 4));
    memoryMiB = lib.min (1024 * memoryGiB * 3 / 4) (1024 * (memoryGiB - 6));
  };
  # the image's build: one core, at idle priority, in this much memory
  imageBuildMemoryGiB = 3;
}
