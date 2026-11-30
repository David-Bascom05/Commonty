{
  config,
  lib,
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

    networking.firewall.enable = true;
  };
}
