# Monty's one registry: every app's manifest together (docs/design/monty.md): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../../rust.nix { inherit pkgs lib; };
  member =
    (rust.workspace { }).workspaceMembers.commonty-monty-all;
  # what tests/screens.rs reads of the app
  window = lib.fileset.toSource {
    root = ../../../app/web;
    fileset = lib.fileset.unions [
      ../../../app/web/shared/kit/sidenav.js
      ../../../app/web/screens/files/files.js
      ../../../app/web/screens/movies/movies.js
      ../../../app/web/screens/photos/editor.js
      ../../../app/web/screens/photos/photos.js
      ../../../app/web/screens/photos/viewer.js
    ];
  };
in
if runTests then
  ((rust.tested member).override (old: {
    testPreRun = "${old.testPreRun or ""}\nexport COMMONTY_WINDOW=${window}";
  })).test
else
  member.build
