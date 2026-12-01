{ inputs, self }:
{ pkgs, lib, ... }:
let
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;
  installed = import ./lib/installed.nix {
    inherit inputs self pkgs;
    unlock = true;
    fleet = {
      releaseSources = [
        # a first place that is down, and the second that is not
        "http://192.168.1.250:81"
        "http://192.168.1.250"
      ];
      releaseCaches = [ "http://192.168.1.250:5000" ];
      releaseKeys = [
        keys.snakeOilEd25519PublicKey
        keys.snakeOilPublicKey
      ];
    };
    boxModules = [
      {
        commonty.update = {
          window = null;
          deadline = 60;
          # the test says when
          interval = "1d";
        };
        commonty.unlock.giveUp = 45;
      }
    ];
  };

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
    no-unlock = release "no-unlock" {
      commonty.fleet.unlockUrl = lib.mkForce "http://192.168.1.250:9";
    };
  };
in
{
  nodes = installed.nodes // {
    worker = {
      imports = [ installed.nodes.worker ];
      # also where releases are published, and a builder
      environment.systemPackages = [ self.packages.${pkgs.stdenv.hostPlatform.system}.commonty ];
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
    sparePublicKey = keys.snakeOilPublicKey;
  };
}
