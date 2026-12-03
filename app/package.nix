# The app for Linux, built as the other workspaces are (nix/rust.nix): each
# crate its own derivation. Other systems are built on GitHub's runners
# (.github/workflows/app.yml)
{
  lib,
  pkgs,
  makeWrapper,
  wrapGAppsHook3,
  pkg-config,
  tpm2-tss,
  libayatana-appindicator,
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
  # the window's crate reads its pages, its isolation frame and fleet.json
  # from beside it
  window = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ./tauri/Cargo.toml
      ./tauri/build.rs
      ./tauri/src
      ./tauri/tauri.conf.json
      ./tauri/capabilities
      ./tauri/icons
      ./web
      ./isolation
      ../fleet.json
    ];
  };
  crates = import ./Cargo.nix {
    inherit pkgs;
    defaultCrateOverrides = pkgs.defaultCrateOverrides // {
      commonty-app-core = _: { src = crate ./core; };
      commonty-app-keystore = _: { src = crate ./keystore; };
      commonty-app = _: {
        src = window;
        workspace_member = "app/tauri";
      };
      tss-esapi-sys = _: {
        nativeBuildInputs = [ pkg-config ];
        buildInputs = [ tpm2-tss ];
      };
    };
  };
  members = crates.workspaceMembers;
  app = members.commonty-app.build;
in
if runTests then
  pkgs.linkFarm "commonty-app-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
    ++ [
      {
        name = "audit";
        path = pkgs.runCommand "commonty-app-audit" { } ''
          ${app}/bin/commonty-app --audit > $out
        '';
      }
    ]
  )
else
  pkgs.stdenv.mkDerivation {
    pname = "commonty-app";
    version = app.crateVersion or "0.1.0";
    dontUnpack = true;
    nativeBuildInputs = [
      makeWrapper
      wrapGAppsHook3
    ];
    buildInputs = [ pkgs.gtk3 ];
    installPhase = ''
      install -Dm755 ${app}/bin/commonty-app $out/bin/commonty-app
    '';
    # the tray icon's library is opened at run time
    preFixup = ''
      gappsWrapperArgs+=(--prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [ libayatana-appindicator ]})
    '';
    meta.mainProgram = "commonty-app";
  }
