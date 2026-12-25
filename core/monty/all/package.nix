# Monty's one registry: every app's manifest together (docs/design/monty.md): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../../rust.nix { inherit pkgs lib; };
  src = root: files: lib.fileset.toSource { inherit root; fileset = lib.fileset.unions files; };
  member =
    (rust.workspace {
      commonty-monty-all = src ./. [
        ./Cargo.toml
        ./src
        ./tests
      ];
    }).workspaceMembers.commonty-monty-all;
  # what tests/screens.rs reads of the app
  window = src ../../../app/web [
    ../../../app/web/kit/sidenav.js
    ../../../app/web/screens/files/files.js
    ../../../app/web/screens/movies/movies.js
    ../../../app/web/screens/photos/photos.js
  ];
in
if runTests then
  ((rust.tested member).override (old: {
    testPreRun = "${old.testPreRun or ""}\nexport COMMONTY_WINDOW=${window}";
  })).test
else
  member.build
