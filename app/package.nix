# The app for Linux. Other systems are built on GitHub's runners
# (.github/workflows/app.yml). `core` and `keystore` build per crate through
# crate2nix like the other workspaces (nix/rust.nix). The window's crate builds
# with Cargo in one derivation: Tauri's build scripts hand each other paths
# inside their own build folders, which per-crate builds do not keep.
{
  lib,
  pkgs,
  rustPlatform,
  wrapGAppsHook3,
  pkg-config,
  openssl,
  tpm2-tss,
  webkitgtk_4_1,
  libsoup_3,
  gtk3,
  librsvg,
  libayatana-appindicator,
  cacert,
  # the check: every crate's tests, and the configuration audit
  runTests ? false,
}:
let
  rust = import ../nix/rust.nix { inherit pkgs lib; };
  crate =
    dir:
    lib.fileset.toSource {
      root = dir;
      fileset = lib.fileset.unions [
        (dir + "/Cargo.toml")
        (dir + "/src")
      ];
    };
  pure =
    (import ./Cargo.nix {
      inherit pkgs;
      defaultCrateOverrides = pkgs.defaultCrateOverrides // {
        commonty-app-core = _: { src = crate ./core; };
        commonty-app-keystore = _: { src = crate ./keystore; };
        tss-esapi-sys = _: {
          nativeBuildInputs = [ pkg-config ];
          buildInputs = [ tpm2-tss ];
        };
      };
    }).workspaceMembers;

  # the workspace, its pages and isolation frame, fleet.json, and the storage
  # crates it uses (net: the app's own connections to the boxes)
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./core/Cargo.toml
      ./core/src
      ./keystore/Cargo.toml
      ./keystore/src
      ./tauri/Cargo.toml
      ./tauri/build.rs
      ./tauri/src
      ./tauri/tauri.conf.json
      ./tauri/capabilities
      ./tauri/icons
      ./web
      ./isolation
      ../fleet.json
      ../storage/Cargo.toml
      ../storage/core
      ../storage/store
      ../storage/net/Cargo.toml
      ../storage/net/src
    ];
  };
  app = rustPlatform.buildRustPackage {
    pname = "commonty-app";
    version = "0.1.0";
    inherit src;
    cargoRoot = "app";
    buildAndTestSubdir = "app";
    cargoLock.lockFile = ./Cargo.lock;
    cargoBuildFlags = [
      "-p"
      "commonty-app"
    ];
    cargoTestFlags = [
      "-p"
      "commonty-app"
    ];
    doCheck = runTests;
    # the updater's HTTP client wants the system's certificates even for the
    # tests' local server
    preCheck = ''
      export SSL_CERT_FILE=${cacert}/etc/ssl/certs/ca-bundle.crt
    '';
    nativeBuildInputs = [
      pkg-config
      wrapGAppsHook3
    ];
    buildInputs = [
      openssl
      tpm2-tss
      webkitgtk_4_1
      libsoup_3
      gtk3
      librsvg
    ];
    # the tray icon's library is opened at run time
    preFixup = ''
      gappsWrapperArgs+=(--prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [ libayatana-appindicator ]})
    '';
    meta.mainProgram = "commonty-app";
  };
in
if runTests then
  pkgs.linkFarm "commonty-app-tests" [
    {
      name = "core";
      path = (rust.tested pure.commonty-app-core).test;
    }
    {
      name = "keystore";
      path = (rust.tested pure.commonty-app-keystore).test;
    }
    {
      name = "window";
      path = app;
    }
    {
      name = "audit";
      path = pkgs.runCommand "commonty-app-audit" { } ''
        ${app}/bin/commonty-app --audit > $out
      '';
    }
  ]
else
  app
