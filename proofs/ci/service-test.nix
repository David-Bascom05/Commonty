{ pkgs }:
let
  bundle = pkgs.runCommand "ci-builder-fixture" { } ''
    mkdir "$out"
    printf accepted > "$out/package"
    printf '%s' '{"fixture":{"path":"package","encoding":"file"}}' > "$out/artifacts.json"
  '';
  expression = pkgs.writeText "ci-builder-fixture.nix" ''
    { source, revision, policy }:
    let result = builtins.derivation {
      name = "isolated-builder-result";
      system = "${pkgs.stdenv.hostPlatform.system}";
      builder = builtins.storePath "${pkgs.bash}" + "/bin/bash";
      args = [ "-c" "''${builtins.storePath "${pkgs.coreutils}"}/bin/cp -R ''${builtins.storePath "${bundle}"} $out" ];
    }; in if builtins.pathExists (builtins.toPath (source + "/attack")) then
      builtins.deepSeq (builtins.readFile /var/lib/commonty-validation/secret) result
    else result
  '';
  builderConfig = pkgs.writeText "builder.json" (
    builtins.toJSON {
      authority_uid = 492;
      socket = "/run/commonty-validation/builder.sock";
      work = "/var/lib/commonty-validation-build";
      plans.fixture = {
        expression = "${expression}";
        sha256 = builtins.hashFile "sha256" expression;
        public_policy = "${pkgs.writeText "public-policy" "{}"}";
        artifact_ids = [ "fixture" ];
      };
    }
  );
  request = pkgs.writeScript "request-build" ''
    #!${pkgs.python3}/bin/python3
    import importlib.util,json,sys
    spec=importlib.util.spec_from_file_location('builder','${./build_service.py}')
    builder=importlib.util.module_from_spec(spec);spec.loader.exec_module(builder)
    try:
      result=builder.request('/run/commonty-validation/builder.sock',
        {'source':sys.argv[1],'revision':'a'*40,'plan':'fixture'},493)
      print(json.dumps(result))
    except Exception as error:
      print(error);sys.exit(1)
  '';
in
pkgs.testers.runNixOSTest {
  name = "commonty-validation-isolation";
  nodes.machine = { lib, ... }: {
    imports = [ ./service.nix ];
    virtualisation.memorySize = 2048;
    nix.settings.substituters = lib.mkForce [ ];
    services.commontyValidation = {
      enable = true;
      authorityConfig = pkgs.writeText "unused-authority.json" "{}";
      validationPolicy = pkgs.writeText "unused-validation.json" "{}";
      inherit builderConfig;
      keyFile = "/var/lib/commonty-validation/secret";
      authorityPackage = pkgs.hello;
      verifierPackage = pkgs.hello;
    };
    systemd.services.commonty-validation.wantedBy = lib.mkForce [ ];
    systemd.services.commonty-validation-build.preStart = ''
      test -e /var/lib/commonty-validation/secret
    '';
    systemd.services.commonty-validation-build.serviceConfig.ExecStartPre = lib.mkForce [ ];
    environment.systemPackages = [
      pkgs.nix
      pkgs.util-linux
      pkgs.python3
    ];
    virtualisation.additionalPaths = [
      bundle
      expression
      request
      pkgs.bash
      pkgs.coreutils
    ];
    nix.settings.experimental-features = [
      "nix-command"
      "flakes"
    ];
  };
  testScript = ''
    machine.start()
    machine.succeed("mkdir -p /var/lib/commonty-validation; printf private > /var/lib/commonty-validation/secret; chown -R commonty-validation:commonty-validation /var/lib/commonty-validation; chmod 700 /var/lib/commonty-validation; chmod 400 /var/lib/commonty-validation/secret")
    machine.succeed("systemctl start commonty-validation-build")
    machine.wait_for_unit("commonty-validation-build.service")
    machine.succeed("mkdir /tmp/source; printf public > /tmp/source/input")
    source = machine.succeed("nix-store --add /tmp/source").strip()
    status, output = machine.execute(f"runuser -u commonty-validation -- ${request} {source}")
    if status != 0:
        print(output)
        print(machine.succeed("journalctl -u nix-daemon --no-pager; dmesg | tail -40"))
        raise Exception("isolated candidate build failed")
    machine.fail(f"runuser -u nobody -- ${request} {source}")
    machine.fail("runuser -u commonty-validation-build -- cat /var/lib/commonty-validation/secret")
    machine.succeed("touch /tmp/source/attack")
    malicious = machine.succeed("nix-store --add /tmp/source").strip()
    machine.fail(f"runuser -u commonty-validation -- ${request} {malicious}")
  '';
}
