{ inputs, self }:
{ pkgs, lib, ... }:
let
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;
  installed = import ../lib/enrolled.nix { inherit inputs self pkgs; };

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
    restart = release "restart" (param "restart");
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
    window-0 = release "window-0" { commonty.update.window = lib.mkForce "0-1"; };
    window-12 = release "window-12" { commonty.update.window = lib.mkForce "12-13"; };
    no-unlock = release "no-unlock" {
      commonty.fleet.unlockUrl = lib.mkForce "http://192.168.1.250:9";
    };
  };
in
{
  nodes = installed.nodes // {
    # with a hardware watchdog, which resets the machine
    box = {
      imports = [ installed.nodes.box ];
      # with the chipset's own timer strapped off: QEMU's ICH9 timer can reset
      # the machine while its driver loads after a reset, and so a second
      # restart would hide why the first happened
      virtualisation.qemu.options = [
        "-device i6300esb"
        "-global ICH9-LPC.noreboot=true"
      ];
    };
    worker = {
      imports = [ installed.nodes.worker ];
      # also where releases are published, and a builder
      environment.systemPackages = [
        self.packages.${pkgs.stdenv.hostPlatform.system}.commonty
        pkgs.git
      ];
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
