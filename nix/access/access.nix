{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.commonty;
in
{
  options.commonty.consolePasswordHashFile = lib.mkOption {
    type = lib.types.nullOr lib.types.str;
    default = null;
    description = "File holding the hash of admin's password at the box's keyboard. It never works over the network.";
  };

  config = {
    users.mutableUsers = false;
    users.users.root.hashedPassword = "!";
    users.users.admin = {
      isNormalUser = true;
      extraGroups = [ "wheel" ];
      openssh.authorizedKeys.keys = cfg.fleet.adminKeys;
      hashedPasswordFile = cfg.consolePasswordHashFile;
    };
    # logging in already took the admin's key and its PIN
    security.sudo.wheelNeedsPassword = false;

    services.openssh = {
      enable = true;
      settings = {
        PasswordAuthentication = false;
        KbdInteractiveAuthentication = false;
        PermitRootLogin = "no";
        AllowUsers = [ "admin" ];
        X11Forwarding = false;
      };
      # keys in authorized_keys files a user could write are not read
      authorizedKeysInHomedir = false;
    };

    # the screen says which machine this is: the admin compares the fingerprint
    # before trusting the box over the network
    environment.etc."issue.d/commonty.issue".source = "/run/commonty-screen.issue";
    systemd.services.commonty-screen = {
      description = "Show the box's address and key fingerprint at its screen";
      wantedBy = [ "multi-user.target" ];
      after = [ "sshd.service" ];
      path = [
        pkgs.openssh
        pkgs.util-linux
      ];
      serviceConfig.Type = "oneshot";
      script = ''
        key=$(ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub | cut -d' ' -f2)
        # \4 is the screen's own word for the address it has now
        printf 'address \\4\nkey     %s\n\n' "$key" >/run/commonty-screen.issue
        agetty --reload
      '';
    };

    networking.firewall.enable = true;
  };
}
