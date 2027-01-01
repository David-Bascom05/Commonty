# Rust through crate2nix: every crate, dependencies included, is its own
# derivation, so a change rebuilds only the crates it touches and the rest
# comes from the cache. The one Cargo.nix, at the root, is generated from the
# one Cargo.lock: after changing dependencies run `nix run .#cargo-nix` (the
# cargo-nix check fails until then).
{ pkgs, lib }:
let
  members = (builtins.fromTOML (builtins.readFile ../Cargo.toml)).workspace.members;
  # crate name -> its folder
  dirs = lib.listToAttrs (
    map (
      m:
      let
        dir = ../. + "/${m}";
      in
      lib.nameValuePair (builtins.fromTOML (builtins.readFile (dir + "/Cargo.toml"))).package.name dir
    ) members
  );
  # A crate's one source, whoever builds it: its folder without the files Nix
  # and the reviewer read, other members under it and, for what ships, its
  # tests: a changed test leaves the boxes as they were. A second source for
  # a crate compiles it and everything on it a second time
  source =
    dir: ships:
    lib.fileset.toSource {
      root = dir;
      fileset = lib.fileset.difference dir (
        lib.fileset.unions (
          [ (lib.fileset.fileFilter (f: f.hasExt "nix" || f.name == "api.txt") dir) ]
          ++ lib.filter (d: d != dir && lib.path.hasPrefix dir d) (lib.attrValues dirs)
          ++ lib.optionals ships (
            [ (lib.fileset.fileFilter (f: f.name == "tests.rs") dir) ]
            ++ map (f: lib.fileset.maybeMissing (dir + "/${f}")) [
              "tests"
              "benches"
              "examples"
            ]
          )
        )
      );
    };
  # features for tests alone, never in a shipped binary (tests/default.nix,
  # shipped-features): crate name -> features
  testOnly = {
    tokio = [ "test-util" ];
    # off in a release (core/storage/store/src/protection.rs)
    commonty-storage = [ "home-loss-protection" ];
  };
  # the ggml engine's C and C++, as core/ai/engine/build.rs builds it, once: the
  # crate itself is built several times over (as shipped, for its own tests, for
  # the tests of what stands on it), and each took these ten minutes again
  engine = pkgs.stdenv.mkDerivation {
    name = "commonty-ai-engine-native";
    src = lib.fileset.toSource {
      root = ./ai/engine;
      fileset = lib.fileset.unions [
        ./ai/engine/native
        ./ai/engine/vendor
      ];
    };
    nativeBuildInputs = [ pkgs.cmake ];
    dontUseCmakeConfigure = true;
    buildPhase = ''
      cmake -S native -B out -DCMAKE_BUILD_TYPE=Release -DCOMMONTY_VULKAN=OFF -DCMAKE_POLICY_VERSION_MINIMUM=3.5
      cmake --build out --config Release --target commonty_engine -j "$NIX_BUILD_CORES"
    '';
    installPhase = "find out -name '*.a' -exec install -Dm644 -t $out {} +";
  };
  # what a member's build needs beside its source: crate name -> attributes
  needs = {
    commonty-ai-engine.COMMONTY_ENGINE_BUILT = "${engine}";
    # the app's version, and the fleet it is built for
    commonty-app-device = {
      src = lib.fileset.toSource {
        root = ../.;
        fileset = lib.fileset.unions [
          ../app/device/Cargo.toml
          ../app/device/build.rs
          ../app/device/src
          ../app/tauri/Cargo.toml
          ../fleet/fleet.json
        ];
      };
      workspace_member = "app/device";
    };
  };
  # what os/ installs on a box
  shipped = [
    "commonty"
    "commonty-ai-box"
    "commonty-ci-executor"
    "commonty-compute-program"
    "commonty-control-agent"
    "commonty-git-box"
    "commonty-mail-box"
    "commonty-movies-convert"
    "commonty-storage-net"
  ];
  # a package set for the tests of home-loss protection itself
  # (tests/default.nix, protected): every member that knows the feature
  rootFeatures = [
    "default"
  ]
  ++ lib.optional (pkgs.commontyHomeLossProtection or false) "home-loss-protection";

  # what Cargo reads to know a workspace, and of `whole` what it compiles: the
  # other members' targets are there by name alone, so a change in one, or a
  # new file beside them, leaves what is built from this as it was
  tree =
    {
      root,
      lock,
      of,
      whole ? [ ],
    }:
    let
      named = m: lib.concatMap (d: lib.optionals (builtins.pathExists d) (lib.filesystem.listFilesRecursive d)) [
        (../. + "/${m}/src")
        (../. + "/${m}/benches")
      ];
      # a file that makes a target: Cargo finds it by itself, or the manifest names it
      target =
        m:
        let
          t = lib.importTOML (../. + "/${m}/Cargo.toml");
          given = lib.catAttrs "path" ([ (t.lib or { }) ] ++ t.bin or [ ] ++ t.bench or [ ]);
        in
        f:
        lib.elem f ([ "src/lib.rs" "src/main.rs" ] ++ given) || lib.hasPrefix "src/bin/" f || lib.hasPrefix "benches/" f;
      names = lib.concatMap (
        m:
        map (f: "${m}/${f}") (
          lib.filter (f: lib.hasSuffix ".rs" f && target m f) (
            map (f: lib.removePrefix "${toString (../. + "/${m}")}/" (toString f)) (named m)
          )
        )
      ) (lib.subtractLists whole of);
      files = lib.fileset.toSource {
        root = ../.;
        fileset = lib.fileset.unions (
          map (m: ../. + "/${m}/Cargo.toml") of
          ++ map (m: ../. + "/${m}/src") whole
          ++ map (m: lib.fileset.maybeMissing (../. + "/${m}/benches")) whole
        );
      };
    in
    pkgs.runCommand "source" { names = lib.concatLines names; passAsFile = [ "names" ]; } ''
      cp -r ${files} $out
      chmod -R u+w $out
      cd $out
      cp ${root} Cargo.toml
      cp ${lock} Cargo.lock
      while read -r f; do [ -z "$f" ] || install -Dm644 /dev/null "$f"; done < "$namesPath"
    '';

  # our crates at opt-level 1 on every core, not as shipped on one, and an
  # overflow fails. The outside crates are the shipped ones, which main keeps
  # (.github/nix-crates.py)
  quickly =
    overrides: pkgs: attrs:
    pkgs.buildRustCrate.override { defaultCrateOverrides = overrides; } (
      attrs
      // lib.optionalAttrs (dirs ? ${attrs.crateName}) {
        codegenUnits = 16;
        extraRustcOpts = (attrs.extraRustcOpts or [ ]) ++ [
          "-C opt-level=1"
          "-C lto=off"
          "-C overflow-checks=on"
        ];
      }
    );

in
{
  inherit testOnly shipped;

  # the workspace's members; `sources`: crate name -> another source than its own
  workspace =
    sources:
    let
      overrides =
        pkgs.defaultCrateOverrides
        # crate2nix reads reqwest's `dep:rustls` as its feature `rustls`, which
        # turns on aws-lc-rs through rustls; Cargo does not, and aws-lc-rs is
        # not in Cargo.lock: the crates build with ring only, as under Cargo
        // lib.genAttrs [ "reqwest" "rustls" "rustls-webpki" "tokio-rustls" "hyper-rustls" ] (
          _: attrs: { features = lib.filter (f: !(lib.hasInfix "aws" f)) (attrs.features or [ ]); }
        )
        # the music player's libopus, found by pkg-config as under Cargo
        # (alsa-sys, for cpal, is in nixpkgs' own overrides)
        // {
          audiopus_sys = _: {
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = [ pkgs.libopus ];
          };
          # the key store's TPM library
          tss-esapi-sys = _: {
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = [ pkgs.tpm2-tss ];
          };
          # security keys over USB (app/authn)
          hidapi = _: {
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = [ pkgs.udev ];
          };
        }
        # n0-future (under iroh) asks for tokio's test-util in its ordinary
        # dependencies but uses it only in its own tests: a shipped binary
        # leaves it out (testOnly, the shipped-features check). A crate's
        # own tests get it back (tested, below)
        // {
          tokio = attrs: { features = lib.filter (f: !(lib.elem f testOnly.tokio)) (attrs.features or [ ]); };
        }
        // lib.mapAttrs (
          name: dir: attrs:
          {
            src = sources.${name} or (source dir true);
          }
          # a Worker's crate without its entry points, which only wasm has
          // lib.optionalAttrs (lib.hasSuffix "-worker" name) {
            features = lib.remove "library" (attrs.features or [ ]);
          }
          // needs.${name} or { }
        ) dirs;
      cargo = import ../Cargo.nix {
        inherit pkgs rootFeatures;
        defaultCrateOverrides = overrides;
      };
      # a library has one set of features for all the box's programs, as Cargo
      # gives a workspace: resolved for each program alone, 121 of 608 crates
      # had several, and all above them were compiled for each
      beside =
        how: member:
        (cargo.internal.builtRustCratesWithFeatures {
          packageId = "box";
          features = [ ];
          runTests = false;
          buildRustCrateForPkgsFunc =
            how;
          crateConfigs = cargo.internal.crates // {
            box = {
              crateName = "box";
              dependencies = map (name: {
                inherit name;
                inherit (cargo.workspaceMembers.${name}) packageId;
                features = rootFeatures;
              }) (lib.unique (shipped ++ [ member ]));
            };
          };
        }).crates.${cargo.workspaceMembers.${member}.packageId};
    in
    cargo
    // {
      inherit overrides;
      workspaceMembers = lib.mapAttrs (
        name: member:
        member
        // {
          # overridden, it is built alone, as crate2nix has it
          build =
            beside (pkgs: pkgs.buildRustCrate.override { defaultCrateOverrides = overrides; }) name
            // { inherit (member.build) override; };
          # the same, made `quickly`: for a check that asks what a program says, not how fast
          quick = beside (quickly overrides) name;
          alone = member.build;
          # its integration tests as programs, to be run elsewhere (a VM test)
          testPrograms =
            ((cargo.internal.builtRustCratesWithFeatures {
              inherit (member) packageId;
              features = rootFeatures;
              runTests = true;
              buildRustCrateForPkgsFunc =
                pkgs:
                pkgs.buildRustCrate.override {
                  defaultCrateOverrides = overrides // {
                    tokio = _: { };
                    ${name} = attrs: overrides.${name} attrs // { src = sources.${name} or (source dirs.${name} false); };
                  };
                };
            }).crates.${member.packageId}
            ).override
              { buildTests = true; };
          testSource = sources.${name} or (source dirs.${name} false);
        }
      ) cargo.workspaceMembers;
    };

  # a member with its unit and integration tests run; pipefail, as crate2nix
  # pipes each test into tee and would otherwise pass a failing test. The
  # crate is built in release mode, where overflow checks are off: they go
  # back on for the member under test, so an overflow fails the test as it
  # does under `cargo test` (its dependencies stay as built, and cached)
  tested =
    member:
    member.alone.override (old: {
      runTests = true;
      testPreRun = "set -o pipefail";
      crateOverrides = old.crateOverrides // {
        # a test may pause tokio's clock (test-util): the features as asked
        tokio = _: { };
        ${member.packageId} =
          attrs:
          let
            o = (old.crateOverrides.${member.packageId} or (_: { })) attrs;
          in
          o
          // {
            src = member.testSource;
            extraRustcOpts = (o.extraRustcOpts or attrs.extraRustcOpts or [ ]) ++ [ "-C overflow-checks=on" ];
          };
      };
    });

  # a member's test programs alone, made `quickly`, for a long test of many of our
  # crates, and none built a second time for the library that `tested` puts beside
  # them
  testPrograms =
    made: name:
    let
      member = made.workspaceMembers.${name};
      overrides = made.overrides // {
        # a test may pause tokio's clock (test-util): the features as asked
        tokio = _: { };
        ${member.packageId} =
          attrs: (made.overrides.${member.packageId} or (_: { })) attrs // { src = member.testSource; };
      };
    in
    (made.internal.builtRustCratesWithFeatures {
      inherit (member) packageId;
      features = rootFeatures;
      runTests = true;
      buildRustCrateForPkgsFunc = quickly overrides;
    }).crates.${member.packageId}.override
      { buildTests = true; };

  # the workspace as Cargo itself needs it, for the builds that go through
  # Cargo (the wasm Worker, the app's window): the manifests, the lock, every
  # member's sources and benches, and `extra`
  cargoSource =
    extra:
    lib.fileset.toSource {
      root = ../.;
      fileset = lib.fileset.unions (
        [
          ../Cargo.toml
          ../Cargo.lock
        ]
        ++ lib.concatMap (m: [
          (../. + "/${m}/Cargo.toml")
          (../. + "/${m}/src")
          # a [[bench]] named in a manifest must be there for Cargo to load it
          (lib.fileset.maybeMissing (../. + "/${m}/benches"))
        ]) members
        ++ extra
      );
    };

  # one member as Cargo builds a Worker's wasm from it: a workspace of the
  # members it stands on, with their part of the lock. A change to another
  # member, or to the lock for one, leaves it as it is
  alone =
    member:
    let
      toml = p: builtins.fromTOML (builtins.readFile p);
      manifest = m: toml (../. + "/${m}/Cargo.toml");
      nameOf = lib.genAttrs members (m: (manifest m).package.name);
      packages = (toml ../Cargo.lock).package;
      byName = lib.groupBy (p: p.name) packages;
      # the lock gives a dependency's version and source where its name is not enough
      locked =
        dependency:
        let
          said = lib.splitString " " dependency;
          is = i: v: lib.length said <= i || lib.elemAt said i == v;
        in
        lib.filter (p: is 1 p.version && is 2 "(${p.source or ""})") byName.${lib.head said};
      item = p: {
        key = "${p.name} ${p.version} ${p.source or ""}";
        inherit p;
      };
      reached = lib.genAttrs (map (i: i.key) (
        builtins.genericClosure {
          startSet = map item byName.${member};
          operator = i: map item (lib.concatMap locked (i.p.dependencies or [ ]));
        }
      )) (_: true);
      kept = lib.filter (p: reached ? ${(item p).key}) packages;
      # its tests' members too: Cargo reads their manifests, and compiles none
      ours = lib.filter (m: lib.any (p: !(p ? source) && p.name == nameOf.${m}) kept) members;
      folder = lib.listToAttrs (map (m: lib.nameValuePair nameOf.${m} m) members);
      onPath =
        t:
        lib.concatMap (kind: lib.mapAttrsToList (n: d: d.package or n) (lib.filterAttrs (_: d: d ? path) (t.${kind} or { }))) [
          "dependencies"
          "build-dependencies"
        ];
      compiled = builtins.genericClosure {
        startSet = [ { key = folder.${member}; } ];
        operator =
          i:
          let
            t = manifest i.key;
          in
          map (n: { key = folder.${n}; }) (lib.concatMap onPath ([ t ] ++ lib.attrValues (t.target or { })));
      };
      json = builtins.toJSON;
      entry =
        p:
        "\n[[package]]\n"
        + lib.concatMapStrings (k: lib.optionalString (p ? ${k}) "${k} = ${json p.${k}}\n") [
          "name"
          "version"
          "source"
          "checksum"
          "dependencies"
        ];
      # more than Cargo would write (it drops what no member asks for), so a
      # build from it cannot say --locked; importCargoLock pins every checksum
      lock = "version = 4\n" + lib.concatMapStrings entry kept;
      root = builtins.split "\nmembers = \\[[^]]*]" (builtins.readFile ../Cargo.toml);
    in
    assert lib.length root == 3;
    # a member taken from there has no path in the manifest, and `compiled` would miss it
    assert !((toml ../Cargo.toml).workspace ? dependencies);
    {
      inherit lock;
      src = tree {
        root = builtins.toFile "Cargo.toml" "${lib.head root}\nmembers = ${json ours}${lib.last root}";
        lock = builtins.toFile "Cargo.lock" lock;
        of = ours;
        whole = map (i: i.key) compiled;
      };
    };

  # the workspace as Cargo knows it, with nothing to compile (tests/default.nix, cargo-nix)
  manifests = tree {
    root = ../Cargo.toml;
    lock = ../Cargo.lock;
    of = members;
  };
}
