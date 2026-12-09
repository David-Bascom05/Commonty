# A game server's VM (docs/design/games.md, Shape): one image for every game.
# The runner installs and runs the server's egg as the `container` user in
# /home/container, as the eggs expect, with the runtimes eggs reach for:
# SteamCMD inside steam-run (a usual Linux's libraries), Wine with a virtual
# display for Windows servers, Java, .NET, Mono, Python. The host hands the
# spec in at /run/commonty-game/spec.json and speaks to the runner on
# /run/commonty-game/control.sock; how they get there is the remote
# computer's (docs/design/compute.md).
{
  pkgs,
  lib,
  config,
  ...
}:
let
  cfg = config.commonty.gameGuest;
  # SteamCMD and the Steam runtime are unfree: allowed here, by name, and
  # nowhere else (the box's own package set is untouched)
  guestPkgs = import pkgs.path {
    inherit (pkgs.stdenv.hostPlatform) system;
    config.allowUnfreePredicate =
      p:
      builtins.elem (lib.getName p) [
        "steamcmd"
        "steam-unwrapped"
        "steam-run"
        "steam"
      ];
  };
  runner = pkgs.callPackage ./package.nix { runner = true; };
  # what eggs' install scripts and startup lines call; the runtimes only in
  # the image (the runner's VM test leaves them out)
  base = with guestPkgs; [
    bash
    coreutils
    findutils
    gnugrep
    gnused
    gawk
    curl
    wget
    jq
    unzip
    zip
    gnutar
    gzip
    xz
    file
    git
    cacert
    iproute2
    procps
    python3
  ];
  runtimes = with guestPkgs; [
    jdk21_headless
    dotnet-runtime_8
    mono
    steamcmd
    steam-run
    wineWow64Packages.stable
    winetricks
    xvfb
  ];
  tools = base ++ lib.optionals cfg.runtimes runtimes;
in
{
  options.commonty.gameGuest.runtimes = lib.mkOption {
    type = lib.types.bool;
    default = true;
  };
  config = {
  system.stateVersion = "26.05";
  boot.loader.grub.enable = true;
  boot.loader.grub.device = "/dev/vda";
  boot.initrd.availableKernelModules = [
    "virtio_pci"
    "virtio_blk"
    "virtio_console"
    "virtio_net"
  ];
  boot.growPartition = true;
  fileSystems."/" = {
    device = "/dev/disk/by-label/nixos";
    fsType = "ext4";
    autoResize = true;
  };
  networking.hostName = "game";
  networking.useDHCP = true;
  # the private network reaches every port of the VM, and only invited
  # people reach the private network (games.md, Joining); RCON stays on loopback
  networking.firewall.enable = false;
  services.openssh.enable = false;
  services.getty.autologinUser = null;

  users.users.container = {
    isSystemUser = true;
    group = "container";
    home = "/home/container";
    createHome = true;
  };
  users.groups.container = { };
  # the eggs' own paths
  systemd.tmpfiles.rules = [
    "d /home/container 0750 container container -"
    "L+ /mnt/server - - - - /home/container"
    "d /var/lib/commonty-game 0700 container container -"
    "d /run/commonty-game 0750 container container -"
  ];

  environment.systemPackages = tools ++ [ runner ];

  systemd.services.commonty-game = {
    wantedBy = [ "multi-user.target" ];
    after = [
      "network-online.target"
      "local-fs.target"
    ];
    wants = [ "network-online.target" ];
    unitConfig.ConditionPathExists = "/run/commonty-game/spec.json";
    path = tools;
    environment = lib.optionalAttrs cfg.runtimes {
      COMMONTY_GAME_WRAP = "steam-run";
      COMMONTY_GAME_XVFB = "${guestPkgs.xvfb}/bin/Xvfb";
    } // {
      SSL_CERT_FILE = "${guestPkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
    };
    serviceConfig = {
      User = "container";
      Group = "container";
      ExecStart = "${runner}/bin/commonty-game-runner /run/commonty-game/spec.json /var/lib/commonty-game /home/container /run/commonty-game/control.sock";
      # the game's stop takes up to a minute, then the save
      TimeoutStopSec = 120;
      KillMode = "mixed";
      Restart = "on-failure";
      RestartSec = 15;
      UMask = "0077";
      NoNewPrivileges = true;
      PrivateTmp = true;
      ProtectSystem = "strict";
      ReadWritePaths = [
        "/home/container"
        "/var/lib/commonty-game"
        "/run/commonty-game"
      ];
      ProtectKernelTunables = true;
      ProtectKernelModules = true;
      ProtectControlGroups = true;
      RestrictSUIDSGID = true;
      LockPersonality = true;
    };
  };
  };
}
