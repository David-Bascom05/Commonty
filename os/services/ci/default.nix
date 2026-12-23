# Host adapter only. Workflow commands run exclusively inside per-job VMs.
{ config, options, lib, pkgs, ... }:
let
  cfg = config.commonty.ci;
  settings = pkgs.writeText "commonty-ci.json" (builtins.toJSON (cfg.settings // {
    spool = cfg.stateDir;
    private_dir = cfg.privateDir;
    runtime = "/run/commonty-ci";
    systemd_run = "${pkgs.systemd}/bin/systemd-run";
    systemctl = "${pkgs.systemd}/bin/systemctl";
    executable = lib.getExe cfg.package;
    user = "commonty-ci";
    installed_dir = cfg.images.installedDir;
    # each attempt's disks on a dataset of its own, its quota the job's
    # scratch (core/ci/executor/src/disks.rs): the spool must be on ZFS
    zfs = lib.getExe' config.boot.zfs.package "zfs";
    disks = cfg.disksDir;
    jobs_at_once = cfg.jobsAtOnce;
  } // lib.optionalAttrs (cfg.cacheGiB > 0) {
    # the owner's caches, a disk a repository and image (cache.rs)
    caches = { dir = cfg.cachesDir; gib = cfg.cacheGiB; };
  } // {
    installed = cfg.installed // {
      qemu = "${pkgs.qemu_kvm}/bin/qemu-system-x86_64";
      qemu_img = "${pkgs.qemu_kvm}/bin/qemu-img";
      # Linux jobs on Cloud Hypervisor, Windows jobs on QEMU
      # (docs/design/ci.md, VM engines; cfg.engines)
      cloud_hypervisor = {
        binary = lib.getExe' pkgs.cloud-hypervisor "cloud-hypervisor";
        firmware = "${pkgs.OVMF-cloud-hypervisor.fd}/FV/CLOUDHV.fd";
        passt = lib.getExe' pkgs.passt "passt";
      };
      engines = cfg.engines;
    } // lib.optionalAttrs (builtins.elem "windows" cfg.images.build || builtins.elem "windows-lean" cfg.images.build) {
      # Windows guests boot UEFI with Secure Boot and a TPM of their own
      windows = (pkgs.callPackage ../../../core/ci/images/windows { }).firmware;
    };
  }));
in {
  imports = [ ./images.nix ];
  options.commonty.ci = {
    enable = lib.mkEnableOption "the installed isolated CI job adapter";
    package = lib.mkOption { type = lib.types.package; default = pkgs.callPackage ../../../core/ci/package.nix { }; };
    settings = lib.mkOption {
      type = lib.types.attrs; default = { };
      description = "Installed fleet/controller/box pins. No job secrets or workflow commands.";
    };
    installed = lib.mkOption {
      type = lib.types.attrs; default = { };
      description = "Signed guest image catalog, actual host architecture and explicit resource ceilings.";
    };
    engines = lib.mkOption {
      type = lib.types.submodule {
        options = {
          linux = lib.mkOption { type = lib.types.enum [ "qemu" "cloud-hypervisor" ]; default = "cloud-hypervisor"; };
          # Cloud Hypervisor only once Windows passes its VM tests there on Intel and AMD
          windows = lib.mkOption { type = lib.types.enum [ "qemu" "cloud-hypervisor" ]; default = "qemu"; };
        };
      };
      default = { };
      description = "The VM engine each OS's jobs run on, where the job's image boots on it; QEMU otherwise.";
    };
    uid = lib.mkOption { type = lib.types.ints.between 1 65535; default = 62401; description = "Stable dedicated CI UID, also used by the independently checked egress firewall."; };
    privateDir = lib.mkOption { type = lib.types.str; default = "/var/lib/commonty-ci-private"; };
    stateDir = lib.mkOption { type = lib.types.str; default = "/data/ci"; };
    # beside the spool, never in it (the CI user owns the spool): root's alone
    disksDir = lib.mkOption { type = lib.types.str; default = "/data/ci-disks"; };
    jobsAtOnce = lib.mkOption {
      type = lib.types.ints.positive;
      default = 4;
      description = "The most CI jobs of its owner the box runs at once, as far as they fit its cores and memory.";
    };
    cachesDir = lib.mkOption { type = lib.types.str; default = "/data/ci-caches"; };
    cacheGiB = lib.mkOption {
      type = lib.types.ints.unsigned;
      default = 64;
      description = "The most the box's CI caches take on disk; 0 for none.";
    };
  };
  config = lib.mkIf cfg.enable ({
    assertions = [{
      assertion = pkgs.stdenv.hostPlatform.system == "x86_64-linux";
      message = "This installed KVM adapter requires an x86_64 Linux host; other hosts need their native verified adapter.";
    }];
    users.groups.commonty-ci = { };
    users.users.commonty-ci = { uid = cfg.uid; isSystemUser = true; group = "commonty-ci"; extraGroups = [ "kvm" ]; };
    environment.systemPackages = [ cfg.package ];
    environment.etc."commonty-ci/config.json".source = settings;
    systemd.tmpfiles.rules = [
      "d ${cfg.privateDir} 0700 root root -"
      "d ${cfg.stateDir} 0700 commonty-ci commonty-ci -"
      "d ${cfg.stateDir}/inputs 0700 commonty-ci commonty-ci -"
      "d ${cfg.disksDir} 0711 root root -"
      "d ${cfg.cachesDir} 0700 commonty-ci commonty-ci -"
      "d /run/commonty-ci 0700 root root -"
      "d /run/commonty-ci/inbox 0700 root root -"
    ];
    systemd.services.commonty-ci-transport = {
      wantedBy = [ "multi-user.target" ];
      before = [ "commonty-control.service" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${lib.getExe cfg.package} transport-init";
        UMask = "0077";
      };
    };
    # QEMU's user networking and passt (Cloud Hypervisor's) provide no
    # forwarded inbound ports, and both open the job's connections as sockets
    # of the CI user. This independent host rule prevents those outbound
    # sockets reaching local/LAN/metadata/job services, including a public
    # address assigned to this host itself.
    networking.nftables.enable = true;
    networking.nftables.tables.commonty-ci = {
      family = "inet";
      content = ''
        chain output {
          type filter hook output priority filter; policy accept;
          meta skuid ${toString cfg.uid} fib daddr type local reject
          meta skuid ${toString cfg.uid} ip daddr { 0.0.0.0/8, 10.0.0.0/8, 100.64.0.0/10,
            127.0.0.0/8, 169.254.0.0/16, 172.16.0.0/12, 192.0.0.0/24,
            192.168.0.0/16, 198.18.0.0/15, 224.0.0.0/4, 240.0.0.0/4 } reject
          meta skuid ${toString cfg.uid} meta nfproto ipv6 reject
        }
      '';
    };
  } // lib.optionalAttrs (options ? commonty.control.capabilities) {
    # Included in the release-signed descriptor; node self-report cannot add an
    # image or architecture that was not admitted by this installed release.
    # the images built on the box by label too (images.nix): a job names
    # one, and the controller places it only on a box that offers it
    commonty.control.capabilities = map (image: "ci-image:${image}")
      (builtins.attrNames (cfg.installed.images or { }) ++ cfg.images.build);
  });
}
