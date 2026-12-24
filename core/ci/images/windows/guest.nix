# The Windows guest's programs, cross-built: the executor (its guest side,
# core/ci/executor) and the pinned engine, as .exe files the image build
# copies in (build.sh). Same sources and pins as the Linux guest's.
{ pkgs, lib }:
let
  cross = pkgs.pkgsCross.mingwW64;
  # the executor as core/ci/package.nix builds it, for Windows: the
  # workspace's crates with mingw's pthreads, which Rust's std links
  crate = dir: lib.fileset.toSource {
    root = dir;
    fileset = lib.fileset.unions [ (dir + "/Cargo.toml") (dir + "/src") (lib.fileset.maybeMissing (dir + "/tests")) ];
  };
  sources = {
    commonty-ci-core = crate ../../core;
    commonty-ci-client = crate ../../client;
    commonty-ci-workflow = crate ../../workflow;
    commonty-ci-executor = crate ../../executor;
    commonty-vmm = crate ../../../vmm;
    commonty-control-core = crate ../../../control/core;
    commonty-control-worker = crate ../../../control/worker;
    commonty-accounts-core = crate ../../../accounts/core;
    commonty-accounts-wire = crate ../../../accounts/wire;
    commonty-storage-pieces = crate ../../../storage/pieces;
  };
  workspace = import ../../../../Cargo.nix {
    pkgs = cross;
    buildRustCrateForPkgs = p:
      let
        extra = args: args // {
          buildInputs = (args.buildInputs or [ ]) ++ lib.optional p.stdenv.hostPlatform.isWindows p.windows.pthreads;
        } // lib.optionalAttrs (args.crateName == "winapi") {
          # mingw's own import libraries, not winapi's bundled ones
          WINAPI_NO_BUNDLED_LIBRARIES = "1";
        };
      in {
        __functor = _: args: p.buildRustCrate (extra args);
        override = o: args: (p.buildRustCrate.override o) (extra args);
      };
    defaultCrateOverrides = cross.defaultCrateOverrides // lib.mapAttrs (_: src: _: { inherit src; }) sources // {
      # rusqlite builds its own SQLite (feature `bundled`, core/storage/store):
      # nixpkgs' override would link the system one, whose mingw build
      # (with Tcl) does not build
      libsqlite3-sys = _: { };
      # buildRustCrate renames a dashed binary without its .exe: named
      # as rustc writes it, renamed below
      commonty-ci-executor = _: {
        src = sources.commonty-ci-executor;
        crateBin = [ { name = "commonty_ci_executor"; path = "src/main.rs"; } ];
      };
    };
  };
  executor = workspace.workspaceMembers.commonty-ci-executor.build;
  engine = cross.callPackage ../../engine.nix { };
in
pkgs.runCommand "commonty-ci-windows-guest" { nativeBuildInputs = [ pkgs.file ]; } ''
  mkdir $out
  cp ${executor}/bin/commonty_ci_executor.exe $out/commonty-ci-executor.exe
  cp ${engine}/bin/wrkflw.exe $out/
  # mingw's runtime libraries the programs link, beside them
  for dll in ${cross.windows.pthreads}/bin/*.dll; do cp "$dll" $out/; done
  file $out/*.exe | grep -q 'PE32+ executable' || { file $out/*.exe; exit 1; }
''
