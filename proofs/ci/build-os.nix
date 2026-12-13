# Installed reviewed expression. Candidate evaluation occurs as the isolated
# evaluator UID, never on the signing authority. parameters is installed policy.
{
  source,
  revision,
  policy,
  parameters,
}:
let
  p = builtins.fromJSON parameters;
  pkgs = import (builtins.toPath p.nixpkgs) { system = p.system; };
  candidate = builtins.getFlake ("path:" + source);
  reviewed = builtins.toPath p.reviewedSource;
  cli = builtins.toPath p.manifestTool;
  systems = builtins.listToAttrs (
    map (name: {
      inherit name;
      value = candidate.nixosConfigurations.${name}.config.system.build.toplevel;
    }) p.boxes
  );
  storage = candidate.packages.${p.system}.storage;
  test = pkgs.testers.runNixOSTest (
    { config, ... }: {
      name = "release-storage-retention";
      globalTimeout = 900;
      node.specialArgs = {
        inputs = candidate.inputs;
      };
      imports = [
        (import (reviewed + "/tests/storage/retention.nix") {
          inputs = candidate.inputs;
          storageModule = builtins.toPath (source + "/os/services/storage");
          self.packages.${p.system}.storage = storage;
        })
      ];
      testScript =
        "nix = ${builtins.toJSON (config.passthru.scriptEnv or { })}\n"
        + builtins.readFile (reviewed + "/tests/storage/retention.py");
      defaults.virtualisation.restrictNetwork = true;
    }
  );
  vendor = pkgs.rustPlatform.importCargoLock { lockFile = builtins.toPath (source + "/Cargo.lock"); };
  unitDriver = pkgs.writeShellApplication {
    name = "validate";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.cargo
      pkgs.rustc
      pkgs.pkg-config
      pkgs.gcc
      pkgs.python3
      pkgs.nodejs
      pkgs.git
    ];
    text = ''
      cp -R ${builtins.toPath source} work
      chmod -R u+w work
      cd work
      export CARGO_HOME="$TMPDIR/cargo-home"
      export CARGO_TARGET_DIR="$TMPDIR/cargo-target"
      export CARGO_BUILD_JOBS=2
      export PKG_CONFIG_PATH="${pkgs.openssl.dev}/lib/pkgconfig:${pkgs.tpm2-tss.dev}/lib/pkgconfig:${pkgs.udev.dev}/lib/pkgconfig"
      mkdir -p "$CARGO_HOME"
      cat > "$CARGO_HOME/config.toml" <<'CONFIG'
      [source.crates-io]
      replace-with = "vendored-sources"
      [source.vendored-sources]
      directory = "${vendor}"
      CONFIG
      cargo test --locked --offline -p commonty-storage-core -p commonty-storage -p commonty-storage-net -p commonty-network -p commonty-transport -p commonty-accounts-keys -p commonty-mail-core -p commonty-ci-evidence -p commonty-ci-client -p commonty-app-core | tee "$TMPDIR/runtime-tests.log"
      cargo test --locked --offline -p commonty-git --test shared | tee -a "$TMPDIR/runtime-tests.log"
      python3 ${./check-runtime-tests.py} ${reviewed}/.github/storage/requirements.json "$TMPDIR/runtime-tests.log"
      cargo test --locked --offline -p commonty --test validation_gate
      node --test workers/mail/worker.test.mjs
      python3 -m unittest discover -s .github/storage -p 'test_*.py'
      python3 ${reviewed}/.github/storage/coverage.py --root "$PWD" --catalogue .github/storage/requirements.json --require-complete
    '';
  };
  expectedPolicy = builtins.hashFile "sha256" (builtins.toPath policy);
in
pkgs.runCommand "commonty-os-validation-inputs"
  {
    nativeBuildInputs = [
      cli
      pkgs.nix
      pkgs.python3
    ];
    inherit revision;
    roots = builtins.attrValues systems;
    passthru.driver = test.driver;
  }
  ''
    mkdir -p "$out/validators"
    # The same storage package tested by the reviewed VM must occur in every
    # storage-enabled image; a separate good package cannot validate a bad image.
    for root in $roots; do
      python3 ${./check-storage-image.py} "$root" ${storage}
      test "$(sha256sum "$root/etc/commonty-ci/release-policy.json" | cut -d' ' -f1)" = '${expectedPolicy}'
    done
    # Manifest construction needs Nix path-info. Run by the build service after
    # building this closure, using its installed trusted manifest command.
    cat > "$out/systems.json" <<'JSON'
    ${builtins.toJSON (pkgs.lib.mapAttrs (_: root: "${root}") systems)}
    JSON
    ln -s ${test.driver} "$out/validators/storage-retention"
    ln -s ${unitDriver} "$out/validators/storage-runtime"
    cat > "$out/build-metadata.json" <<'JSON'
    ${builtins.toJSON {
      inherit revision;
      kind = "os-manifest";
      manifestTool = "${cli}/bin/commonty";
    }}
    JSON
  ''
