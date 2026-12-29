# The system a site's server runs in (docs/design/sites.md, A site with a
# server): one read-only image for all of them, booted anew each time. It takes
# one site's archive from its disk, starts the member's command as an ordinary
# user, and passes the VM's vsock port on to it once it listens. It has no
# network, no login, and no key; when the server ends, so does the VM.
{
  lib,
  modulesPath,
  pkgs,
  ...
}:
let
  # what the box's side names them (core/sites/box/src/vm.rs, channel.rs)
  disk = "/dev/disk/by-id/virtio-commonty-site";
  head = 8192;
  channel = 8080;
  port = 3000;
  site = "/srv/site";
  start = "/run/site/start.json";
in
{
  imports = [
    (modulesPath + "/profiles/minimal.nix")
    (modulesPath + "/profiles/perlless.nix")
  ];
  system.stateVersion = "26.05";
  networking = {
    hostName = "site";
    useDHCP = false;
    # localhost is one address: a server that listens there is found
    enableIPv6 = false;
    firewall.enable = false;
  };
  boot.initrd.systemd.enable = true;
  boot.initrd.includeDefaultModules = false;
  boot.initrd.availableKernelModules = [
    "virtio_pci"
    "virtio_blk"
  ];
  boot.kernelModules = [ "vmw_vsock_virtio_transport" ];
  nix.enable = false;
  # nobody works in it, and it is never changed: no shell's tools, no way to
  # another user, no other system to switch to
  system.switch.enable = false;
  environment.corePackages = lib.mkForce [ ];
  security.sudo.enable = false;
  security.enableWrappers = false;
  programs.fuse.enable = false;
  programs.nano.enable = false;
  programs.ssh.package = lib.mkForce pkgs.emptyDirectory;
  boot.bcache.enable = false;
  boot.kexec.enable = false;
  boot.swraid.enable = false;
  services.lvm.enable = false;
  powerManagement.enable = false;
  hardware.enableRedistributableFirmware = false;
  services.openssh.enable = false;
  services.getty.autologinUser = null;
  systemd.services."autovt@".enable = false;
  systemd.services."getty@".enable = false;
  systemd.services."serial-getty@".enable = false;
  # what packages bring built for other systems
  programs.nix-ld.enable = true;

  users.users.site = {
    isSystemUser = true;
    group = "site";
  };
  users.groups.site = { };

  systemd.services.site-unpack = {
    description = "The site's archive, from its disk";
    # nothing to run: the box hears that the VM ended, not only that it is late
    unitConfig.FailureAction = "poweroff-immediate";
    requires = [ "dev-disk-by\\x2did-virtio\\x2dcommonty\\x2dsite.device" ];
    after = [ "dev-disk-by\\x2did-virtio\\x2dcommonty\\x2dsite.device" ];
    path = [
      pkgs.gnutar
      pkgs.gzip
      pkgs.jq
    ];
    script = ''
      set -o pipefail
      head -c ${toString head} ${disk} | tr -d '\0' > ${start}
      size=$(jq -er .size ${start})
      # no more than was packed: a disk is of whole blocks. `head` ends first,
      # so what it leaves unread is no error
      { tail -c +${toString (head + 1)} ${disk} || true; } 2>/dev/null | head -c "$size" \
        | tar --extract --gzip --no-same-owner --no-same-permissions --directory ${site}
    '';
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      User = "site";
      # reads the disk; the server itself does not
      SupplementaryGroups = [ "disk" ];
      RuntimeDirectory = "site";
      RuntimeDirectoryPreserve = true;
    };
  };
  systemd.tmpfiles.rules = [
    "d ${site} 0700 site site -"
    "d /srv/home 0700 site site -"
  ];

  systemd.services.site = {
    description = "The site's server";
    wantedBy = [ "multi-user.target" ];
    requires = [ "site-unpack.service" ];
    after = [ "site-unpack.service" ];
    # it is not started again here: the box does that, for the next visitor
    unitConfig = {
      SuccessAction = "poweroff-immediate";
      FailureAction = "poweroff-immediate";
    };
    path = [
      pkgs.bash
      # what the workflow builds with (core/ci/images/ubuntu.nix)
      pkgs.nodejs_24
      pkgs.jq
    ];
    environment = {
      PORT = toString port;
      NODE_ENV = "production";
      HOME = "/srv/home";
    };
    script = ''
      command=$(jq -er .start.command ${start})
      cd -- ${site}/"$(jq -er .start.folder ${start})"
      exec sh -c "$command"
    '';
    serviceConfig = {
      User = "site";
      NoNewPrivileges = true;
      PrivateDevices = true;
      ProtectProc = "invisible";
      CapabilityBoundingSet = "";
      RestrictAddressFamilies = [
        "AF_INET"
        "AF_UNIX"
        "AF_NETLINK"
      ];
      # what is left is the system's, which has to say that it ended
      MemoryMax = "90%";
    };
  };

  # The box takes the server for up once the VM takes a connection: so none is
  # taken before the server does
  systemd.services.site-up = {
    description = "Waits until the site's server listens";
    requires = [ "site.service" ];
    after = [ "site.service" ];
    script = "until (exec 3<>/dev/tcp/127.0.0.1/${toString port}) 2>/dev/null; do sleep 0.05; done";
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      DynamicUser = true;
    };
  };
  systemd.sockets.site-channel = {
    description = "The box's way to the site's server";
    wantedBy = [ "multi-user.target" ];
    requires = [ "site-up.service" ];
    after = [ "site-up.service" ];
    # sockets are made before every service otherwise, and this one after some
    unitConfig.DefaultDependencies = false;
    listenStreams = [ "vsock::${toString channel}" ];
  };
  systemd.services.site-channel = {
    description = "Passes the box's connections on to the site's server";
    serviceConfig = {
      ExecStart = "${pkgs.systemd}/lib/systemd/systemd-socket-proxyd 127.0.0.1:${toString port}";
      DynamicUser = true;
    };
  };
}
