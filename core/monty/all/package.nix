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
in
if runTests then
  ((rust.tested member).override (old: {
    testPreRun = "${old.testPreRun or ""}\nexport COMMONTY_WINDOW=${window}";
  })).test
else
  member.build
