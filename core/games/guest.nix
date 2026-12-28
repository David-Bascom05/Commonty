# A game server's VM (docs/design/games.md, Shape): one image for every game.
# The runner installs and runs the server's egg as the `container` user in
# /home/container, as the eggs expect, with the runtimes eggs reach for:
# SteamCMD inside steam-run (a usual Linux's libraries), Wine with a virtual
# display for Windows servers, Java, .NET, Mono, Python. The box speaks to
# the runner on the game channel, /dev/virtio-ports/commonty.game.0, and
# hands it the spec there after each start (kept for the boot in
# /run/commonty-game/spec.json, which a test may put there instead); the
# VM's own use is /run/commonty-game/control.sock. The runner's state (its
# backups) is on /home beside the server's folder, so a rebuild keeps both
# (core/compute/images/games.nix, the image).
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

  # its files on /home outlive the system disk (a rebuild), so its number is
  # fixed: 999, what the images of 0.46 to 0.48 gave it by themselves
  users.users.container = {
    isSystemUser = true;
    uid = 999;
    group = "container";
    home = "/home/container";
    createHome = true;
  };
  users.groups.container.gid = 999;
  # the eggs' own paths
  systemd.tmpfiles.rules = [
    "d /home/container 0750 container container -"
    "L+ /mnt/server - - - - /home/container"
    "d /home/commonty-game 0700 container container -"
    "d /run/commonty-game 0750 container container -"
  ];

  environment.systemPackages = tools ++ [ runner ];

  # the game channel is the runner's alone
  services.udev.extraRules = ''
    SUBSYSTEM=="virtio-ports", ATTR{name}=="commonty.game.0", OWNER="container", GROUP="container", MODE="0600"
  '';

  systemd.services.commonty-game = {
    wantedBy = [ "multi-user.target" ];
    after = [
      "network-online.target"
      "local-fs.target"
    ];
    wants = [ "network-online.target" ];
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
      ExecStart = "${runner}/bin/commonty-game-runner --spec /run/commonty-game/spec.json --channel /dev/virtio-ports/commonty.game.0 /home/commonty-game /home/container /run/commonty-game/control.sock";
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
        "/home/commonty-game"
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
