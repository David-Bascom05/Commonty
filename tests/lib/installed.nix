# The machines of a test that installs a box from an empty disk, as an admin
# does: a laptop running `commonty install`, the new machine booted from an
# installer, and the same machine booting what was installed (tests/lib/installed.py)
{
  inputs,
  self,
  pkgs,
  boxModules ? [ ],
  # as the install would find it
  pcrBank ? "sha256",
  # the real two-half unlock, against a stand-in service on a "worker"
  # machine; otherwise the box is handed its keys (test-key.nix)
  unlock ? false,
  fleet ? { },
  # data disks, each a pool of its own: virtio-data, virtio-data1, ...
  dataDisks ? 1,
}:
let
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;
  system = pkgs.stdenv.hostPlatform.system;
  serials = pkgs.lib.genList (i: if i == 0 then "data" else "data${toString i}") dataDisks;

  facts = {
    inherit system pcrBank;
    hostId = "8425e349";
    disks = {
      system = [ "/dev/disk/by-id/virtio-system" ];
      data = map (s: "/dev/disk/by-id/virtio-${s}") serials;
    };
    initrdModules = [
      "virtio_blk"
      "virtio_net"
      "virtio_pci"
    ];
  };

  fleetSettings = fleet;
  box = self.lib.mkBox {
    name = "box";
    inherit facts;
    fleet = {
      adminKeys = [ keys.snakeOilEd25519PublicKey ];
      unlockUrl = "http://192.168.1.250:8000";
      # the public half of tests/disks/recovery-key.txt, a key for tests alone
      recoveryRecipient = "age1vgjwf6rgm8ty5wa5t53pzdyctrueyjdememhyd099q50ws4h63js3we8ee";
    }
    // fleetSettings;
    modules = [
      "${inputs.nixpkgs}/nixos/modules/testing/test-instrumentation.nix"
      "${inputs.nixpkgs}/nixos/modules/profiles/qemu-guest.nix"
      {
        commonty.disks.reserve = "512M";
        documentation.enable = false;
        # a VM: linux-firmware (~780 MiB) would only slow every copy of the system
        hardware.enableRedistributableFirmware = pkgs.lib.mkForce false;
        hardware.cpu.amd.updateMicrocode = pkgs.lib.mkForce false;
        hardware.cpu.intel.updateMicrocode = pkgs.lib.mkForce false;
        # the serial line is this machine's screen and keyboard: where the
        # unlock speaks, and takes a typed key
        boot.kernelParams = pkgs.lib.mkAfter [ "console=ttyS0,115200n8" ];
      }
    ]
    ++ [
      (
        if unlock then
          {
            commonty.unlock.wait = 5;
            # for the test to look into the TPM with
            environment.systemPackages = [ pkgs.tpm2-tools ];
            environment.variables.TPM2TOOLS_TCTI = "device:/dev/tpmrm0";
          }
        else
          ./test-key.nix
      )
    ]
    # the box as a test that may use a faster build has it (core/test-build)
    ++ pkgs.lib.optional (pkgs ? commontyTestBuild) {
      nixpkgs.overlays = [ pkgs.commontyTestBuild.overlay ];
    }
    ++ boxModules;
  };
  inherit (box.config.system.build) toplevel diskoScript;

  # the new machine's disks and firmware, the same whichever it boots; only
  # the installed one boots from the system disk
  hardware = boots: {
    virtualisation = {
      useEFIBoot = true;
      useSecureBoot = true;
      tpm.enable = true;
      cores = 2;
      emptyDiskImages = [
        {
          size = 8192;
          driveConfig.deviceExtraOpts = {
            serial = "system";
          }
          // pkgs.lib.optionalAttrs boots { bootindex = "1"; };
        }
      ]
      # each with an id, so a test can pull it out (device_del)
      ++ map (s: {
        size = 1024;
        driveConfig.deviceExtraOpts = {
          serial = s;
          id = "disk-${s}";
        };
      }) serials;
    };
  };
in
{
  inherit toplevel box;
  nodes =
    pkgs.lib.optionalAttrs unlock {
      worker = import ../disks/worker.nix;
      # another machine, with its own TPM, that gets hold of the disks
      thief = {
        imports = [ (hardware true) ];
        virtualisation = {
          memorySize = 2048;
          directBoot.enable = false;
          diskImage = null;
        };
      };
    }
    // {
      laptop = {
        environment.systemPackages = [ self.packages.${system}.commonty ];
        environment.etc."admin-key" = {
          source = keys.snakeOilEd25519PrivateKey;
          mode = "0400";
        };
        nix.settings = {
          experimental-features = [
            "nix-command"
            "flakes"
          ];
          substituters = pkgs.lib.mkForce [ ];
        };
        virtualisation = {
          additionalPaths = [
            toplevel
            diskoScript
          ];
          memorySize = 2048;
          cores = 2;
        };
      };

      installer = {
        imports = [ (hardware false) ];
        services.openssh.enable = true;
        users.users.root.openssh.authorizedKeys.keys = [ keys.snakeOilEd25519PublicKey ];
        boot.supportedFilesystems = [ "zfs" ];
        networking.hostId = "00000001";
        nix.settings.substituters = pkgs.lib.mkForce [ ];
        virtualisation.memorySize = 3072;
      };

      box = {
        imports = [ (hardware true) ];
        virtualisation = {
          memorySize = 2048;
          # nothing but what is on its disks
          directBoot.enable = false;
          diskImage = null;
        };
      };
    };

  scriptEnv = {
    inherit toplevel serials;
    disko = diskoScript;
    facts = facts;
  };
}
