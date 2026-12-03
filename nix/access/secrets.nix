# A box's secrets (docs/design/os.md, Secrets): one file for this box, in the
# repository, encrypted to a key only this box's TPM can use
{
  config,
  lib,
  pkgs,
  inputs,
  ...
}:
let
  cfg = config.commonty;
  key = "/var/lib/commonty/secrets-key";
in
{
  imports = [ inputs.sops-nix.nixosModules.sops ];

  options.commonty.secretsFile = lib.mkOption {
    type = lib.types.nullOr (lib.types.either lib.types.path lib.types.str);
    default = null;
    description = "secrets/<box>.yaml. None until the box has made its key and been given something.";
  };

  config = lib.mkMerge [
    {
      # made once, on the box; the file is only a handle its TPM can use
      systemd.services.commonty-secrets-key = {
        description = "Make this box's key for its secrets";
        wantedBy = [ "multi-user.target" ];
        unitConfig.ConditionPathExists = "!${key}.pub";
        path = [ pkgs.age-plugin-tpm ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
        };
        script = ''
          mkdir -p /var/lib/commonty
          (umask 077 && age-plugin-tpm --generate >${key}.new)
          mv ${key}.new ${key}.txt
          age-plugin-tpm -y ${key}.txt >${key}.pub.new
          mv ${key}.pub.new ${key}.pub
        '';
      };

      sops.age.plugins = [ pkgs.age-plugin-tpm ];
      sops.age.keyFile = "${key}.txt";
      sops.age.sshKeyPaths = [ ];
      sops.gnupg.sshKeyPaths = [ ];
    }

    (lib.mkIf (cfg.secretsFile != null) {
      sops.defaultSopsFile = cfg.secretsFile;
      sops.secrets.console-password-hash.neededForUsers = true;
      commonty.consolePasswordHashFile = config.sops.secrets.console-password-hash.path;
    })
  ];
}
