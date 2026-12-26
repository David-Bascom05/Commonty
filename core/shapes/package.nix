# commonty-shapes (program/), with the parts of ForgeCAD it reads shapes with.
# What fetch.sh fetches, as a fixed output: a release can be built again from
# the store's copy, wherever that repository went
{
  lib,
  rustPlatform,
  fetchgit,
  applyPatches,
}:
let
  # one address, commit and list of folders, fetch.sh's
  said = name: builtins.head (builtins.match ".*\n${name}=\"?([^\"\n]*)\"?\n.*" (builtins.readFile ./fetch.sh));
  fetched = fetchgit {
    url = said "FROM";
    rev = said "AT";
    nonConeMode = true;
    sparseCheckout = [
      "/Cargo.toml"
      "/LICENSE"
    ]
    ++ lib.concatMap (
      c:
      [ "/${c}/" ]
      ++ map (no: "!/${c}/${no}/") [
        "tests"
        "examples"
        "benches"
        "stdparts/third_party"
        "stdparts/resolutions"
      ]
    ) (lib.splitString " " (said "HAS"));
    hash = "sha256-RPcIjn/6Y8KprgRL5dkS0SYPICJIKBke7eH7NZRQ0GQ=";
  };
in
rustPlatform.buildRustPackage {
  pname = "commonty-shapes";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ./program;
    fileset = lib.fileset.unions [
      ./program/Cargo.toml
      ./program/Cargo.lock
      ./program/src
      ./program/tests
    ];
  };
  cargoLock.lockFile = ./program/Cargo.lock;
  postUnpack = "ln -s ${forgecad} forgecad";
  # what it can't do is tried by the release's own build (package.yml): here
  # there is a sandbox around it already
  meta.mainProgram = "commonty-shapes";
}
