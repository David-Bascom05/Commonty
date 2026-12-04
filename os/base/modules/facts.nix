{ config, lib, ... }:
{
  options.commonty.initrdModules = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ ];
    description = "Drivers this box needs before its disks are open: storage and the wired network.";
  };
  config.boot.initrd.availableKernelModules = config.commonty.initrdModules;
}
