# the kernel every box has (os/base/system/kernel.nix), on a machine that can
# run machines of its own
_:
{
  nodes.machine = {
    virtualisation.cores = 4;
    virtualisation.memorySize = 1024;
    virtualisation.qemu.options = [ "-cpu host" ];
  };
}
