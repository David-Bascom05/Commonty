# Import explicitly on a dedicated validation host. No keys or policy are taken
# from the candidate checkout; all paths below belong to installed host config.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.commontyValidation;
  scripts = pkgs.runCommand "commonty-validation-service" { } ''
    mkdir -p "$out"
    cp ${./run.py} "$out/run.py"
    cp ${./service.py} "$out/service.py"
    cp ${./build_service.py} "$out/build_service.py"
  '';
  group = "commonty-validation";
  hardening = {
    NoNewPrivileges = true;
    ProtectSystem = "strict";
    ProtectHome = true;
    PrivateTmp = true;
    PrivateDevices = false; # /dev/kvm is needed by actual VM validation.
    ProtectKernelTunables = true;
    ProtectKernelModules = true;
    ProtectControlGroups = true;
    RestrictSUIDSGID = true;
    RestrictAddressFamilies = [
      "AF_UNIX"
      "AF_INET"
      "AF_INET6"
      "AF_NETLINK"
    ];
    UMask = "0077";
  };
in
{
  options.services.commontyValidation = {
    enable = lib.mkEnableOption "independent, manually requested release validation";
    authorityConfig = lib.mkOption {
      type = lib.types.path;
      description = "Installed service JSON with runner/validation policy, mirror, and socket paths.";
    };
    validationPolicy = lib.mkOption {
      type = lib.types.path;
      description = "Public installed policy used by the request client to verify returned evidence.";
    };
    builderConfig = lib.mkOption {
      type = lib.types.path;
      description = "Installed isolated builder JSON with fixed reviewed build plans.";
    };
    authorityUid = lib.mkOption {
      type = lib.types.int;
      default = 492;
    };
    builderUid = lib.mkOption {
      type = lib.types.int;
      default = 493;
    };
    authorityState = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/commonty-validation";
    };
    builderState = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/commonty-validation-build";
    };
    keyFile = lib.mkOption {
      type = lib.types.str;
      description = "Private authority seed outside the Nix store, readable only by authority UID.";
    };
    verifierPackage = lib.mkOption {
      type = lib.types.package;
      description = "Installed portable commonty-ci-evidence verifier for the request client.";
    };
    authorityPackage = lib.mkOption {
      type = lib.types.package;
      description = "Independently installed attestor, not the candidate binary.";
    };
  };
  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = cfg.authorityUid != cfg.builderUid && cfg.authorityUid != 0 && cfg.builderUid != 0;
        message = "Validation signer and candidate evaluator require separate unprivileged UIDs.";
      }
      {
        assertion = !(lib.hasPrefix "/nix/store/" cfg.keyFile);
        message = "Validation signing key must never enter the public Nix store.";
      }
      {
        assertion =
          !(builtins.elem "commonty-validation-build" config.nix.settings.trusted-users)
          && !(builtins.elem "commonty-validation" config.nix.settings.trusted-users)
          && !(builtins.elem "@${group}" config.nix.settings.trusted-users);
        message = "Validation service users must remain untrusted Nix clients.";
      }
    ];
    environment.systemPackages = [ cfg.verifierPackage ];
    environment.etc."commonty-ci/release-policy.json".source = cfg.validationPolicy;
    users.groups.${group} = { };
    users.users.commonty-validation = {
      isSystemUser = true;
      uid = cfg.authorityUid;
      inherit group;
      extraGroups = [ "kvm" ];
    };
    users.users.commonty-validation-build = {
      isSystemUser = true;
      uid = cfg.builderUid;
      inherit group;
    };
    nix.settings.sandbox = true;
    nix.settings.experimental-features = [
      "nix-command"
      "flakes"
    ];
    # Neither service may be a trusted Nix user: candidate derivations must not
    # request __noChroot or add secret-bearing host bind mounts.
    systemd.tmpfiles.rules = [
      "d /run/commonty-validation 0770 root ${group} -"
      "d ${cfg.authorityState} 0700 commonty-validation ${group} -"
      "d ${cfg.builderState} 0700 commonty-validation-build ${group} -"
    ];
    systemd.services.commonty-validation-build = {
      wantedBy = [ "multi-user.target" ];
      after = [ "nix-daemon.service" ];
      path = [
        pkgs.nix
        pkgs.git
        pkgs.openssh
        pkgs.coreutils
      ];
      serviceConfig = hardening // {
        User = "commonty-validation-build";
        Group = group;
        ExecStart = "${pkgs.python3}/bin/python3 ${scripts}/build_service.py --config ${cfg.builderConfig}";
        ReadWritePaths = [
          cfg.builderState
          "/run/commonty-validation"
        ];
        InaccessiblePaths = [
          cfg.authorityState
          cfg.keyFile
        ];
        WorkingDirectory = cfg.builderState;
        Environment = [ "HOME=${cfg.builderState}" ];
      };
    };
    systemd.services.commonty-validation = {
      wantedBy = [ "multi-user.target" ];
      after = [ "commonty-validation-build.service" ];
      requires = [ "commonty-validation-build.service" ];
      path = [
        pkgs.nix
        pkgs.git
        pkgs.coreutils
        cfg.authorityPackage
      ];
      serviceConfig = hardening // {
        User = "commonty-validation";
        Group = group;
        PrivateTmp = false; # The filesystem isolation sentinel must be host-visible.
        ExecStart = "${pkgs.python3}/bin/python3 ${scripts}/service.py --config ${cfg.authorityConfig}";
        ReadWritePaths = [
          cfg.authorityState
          "/run/commonty-validation"
        ];
        WorkingDirectory = cfg.authorityState;
        Environment = [ "HOME=${cfg.authorityState}" ];
      };
    };
  };
}
