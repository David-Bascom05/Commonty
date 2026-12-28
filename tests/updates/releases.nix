{ inputs, self }:
{ pkgs, lib, ... }:
let
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;
  installed = import ../lib/enrolled.nix { inherit inputs self pkgs; };
  alerts = pkgs.runCommand "alerts-service" { } ''
    mkdir -p $out/alerts $out/unlock
    cp ${../../workers/alerts/worker.js} $out/alerts/worker.js
    cp ${../../workers/alerts/local.mjs} $out/alerts/local.mjs
    cp ${../../workers/alerts/serve.mjs} $out/alerts/serve.mjs
    cp ${../../workers/unlock/worker.js} $out/unlock/worker.js
  '';

  # the releases: the installed system with one thing changed
  release =
    name: change:
    (installed.box.extendModules {
      modules = [
        { environment.etc."release-name".text = name; }
        change
      ];
    }).config.system.build.toplevel;
  param = name: { boot.kernelParams = [ "commonty.test=${name}" ]; };
  # not the box's own kernel (os/base/system/kernel.nix), nor one with its fault
  otherKernel = {
    boot.kernelPackages = lib.mkForce (
      pkgs.linuxPackagesFor inputs.kernel.legacyPackages.${pkgs.stdenv.hostPlatform.system}.linux_6_12
    );
    assertions = lib.mkForce [ ];
    # it has no driver for every watchdog the box's own knows
    boot.initrd.allowMissingModules = true;
  };
  # a part of the OS that must work, not working
  broken = {
    systemd.services.commonty-disk-check.serviceConfig.ExecStart =
      lib.mkForce "${pkgs.coreutils}/bin/false";
  };

  releases = {
    good = release "good" { };
    flat = release "flat" { };
    broken = release "broken" broken;
    bad-service = release "bad-service" {
      systemd.services.some-service = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.Type = "oneshot";
        script = "exit 1";
      };
    };
    no-updater = release "no-updater" {
      systemd.timers.commonty-update.enable = lib.mkForce false;
    };
    no-ssh = release "no-ssh" { services.openssh.enable = lib.mkForce false; };
    # the kernel hangs once it is switched to: only the watchdog gets it back
    hangs = release "hangs" {
      systemd.services.hang = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.Type = "oneshot";
        script = "echo 0 > /proc/sys/kernel/panic; echo c > /proc/sysrq-trigger";
      };
    };
    # the running system alone cannot reach where releases come from
    no-network = release "no-network" {
      systemd.services.cut-off = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
          ExecStart = "${pkgs.iproute2}/bin/ip route add blackhole 192.168.1.250/32";
          ExecStop = "${pkgs.iproute2}/bin/ip route del blackhole 192.168.1.250/32";
        };
      };
    };
    restart = release "restart" (lib.recursiveUpdate otherKernel (param "restart"));
    restart-broken = release "restart-broken" (lib.recursiveUpdate broken (param "restart-broken"));
    never-boots = release "never-boots" {
      boot.initrd.systemd.services.sabotage = {
        requiredBy = [ "initrd.target" ];
        before = [ "initrd.target" ];
        serviceConfig.Type = "oneshot";
        script = "exit 1";
      };
    };
    # switched to, then restarted into in the window to prove it boots
    boot-proof = release "boot-proof" { commonty.update.proveBoot = lib.mkForce true; };
    boot-proof-2 = release "boot-proof-2" { commonty.update.proveBoot = lib.mkForce true; };
    # restarts only from 0:00 to 1:00, or from 12:00 to 13:00: one of them is
    # hours away whenever the test runs (tests/updates/releases-now.py)
    # Both say a restart half an hour ahead, as a real box does
    window-0 = release "window-0" {
      commonty.update.window = lib.mkForce "0-1";
      commonty.update.notice = lib.mkForce 1800;
    };
    window-12 = release "window-12" {
      commonty.update.window = lib.mkForce "12-13";
      commonty.update.notice = lib.mkForce 1800;
    };
    # another kernel, which hangs in the early boot, once the disks are open:
    # only the watchdog the early boot arms gets it back
    hangs-early = release "hangs-early" {
      imports = [ otherKernel ];
      boot.initrd.systemd.services.hang = {
        wantedBy = [ "initrd.target" ];
        after = [ "sysroot.mount" ];
        before = [ "initrd.target" ];
        unitConfig.DefaultDependencies = false;
        serviceConfig.Type = "oneshot";
        script = "echo 0 > /proc/sys/kernel/panic; echo c > /proc/sysrq-trigger";
      };
    };
    no-unlock = release "no-unlock" {
      commonty.fleet.unlockUrl = lib.mkForce "http://192.168.1.250:9";
    };
  };
  # GitHub's workflow runs, which the release commands ask before signing
  github = {
    systemd.services.github = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig.ExecStart = "${pkgs.python3}/bin/python3 ${./github.py}";
    };
    environment.variables.COMMONTY_GITHUB_API = "http://127.0.0.1:8099";
  };
in
{
  nodes = installed.nodes // {
    laptop = {
      imports = [
        installed.nodes.laptop
        github
      ];
    };
    # with a hardware watchdog, which resets the machine
    box = {
      imports = [ installed.nodes.box ];
      virtualisation.qemu.options = [ "-device i6300esb" ];
    };
    worker = {
      imports = [
        installed.nodes.worker
        github
      ];
      # also where releases are published, and a builder
      environment.systemPackages = [
        self.packages.${pkgs.stdenv.hostPlatform.system}.commonty
        pkgs.git
        pkgs.jq
        pkgs.openssl
      ];
      # started once it knows the box (tests/lib/restore.py), which boots
      # beside it: before that nobody answers, as in a house without internet
      systemd.services.unlock.wantedBy = lib.mkForce [ ];
      virtualisation.cores = 2;
      systemd.services.alerts = {
        wantedBy = [ "multi-user.target" ];
        environment = {
          ADMIN_KEYS = keys.snakeOilEd25519PublicKey;
          # fleet.json's releaseKeys (tests/lib/enrolled.nix): the spare signs
          # releases too
          RELEASE_KEYS = "${keys.snakeOilEd25519PublicKey}\n${keys.snakeOilPublicKey}";
          OWNERS = builtins.toJSON { admin = "me@example.org"; };
          FROM = "alerts@example.org";
          MAILBOX = "/tmp/mailbox";
          SILENCE = "45";
          WAVE = "40";
          ASK = "10";
          # every question reads the boxes afresh, as the test steps expect
          VIEW_KEPT = "0";
        };
        serviceConfig.ExecStart = "${pkgs.nodejs}/bin/node ${alerts}/alerts/serve.mjs";
      };
      services.nginx = {
        enable = true;
        virtualHosts.releases = {
          default = true;
          root = "/srv/release";
        };
      };
      services.nix-serve.enable = true;
      virtualisation.additionalPaths = lib.attrValues releases;
      virtualisation.memorySize = 2048;
    };
  };
  passthru.systems = releases // {
    installed = installed.toplevel;
  };
  passthru.scriptEnv = installed.scriptEnv // {
    # as text, so the script's type check sees one map of names to systems
    releases = builtins.toJSON releases;
    spareKey = "${keys.snakeOilPrivateKey}";
    adminKey = "${keys.snakeOilEd25519PrivateKey}";
    sparePublicKey = keys.snakeOilPublicKey;
    adminPublicKey = keys.snakeOilEd25519PublicKey;
  };
}
