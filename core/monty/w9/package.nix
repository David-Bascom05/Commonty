# What Settings, Devices and the other W9 apps publish to Monty (docs/design/monty.md, W9): its
# tests, or the library. The tests read the window's files (routes, tabs, control marks), given
# as COMMONTY_WINDOW
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../../rust.nix { inherit pkgs lib; };
  member =
    (rust.workspace { }).workspaceMembers.commonty-monty-w9;
  window = lib.fileset.toSource {
    root = ../../../app/web;
    fileset = ../../../app/web;
  };
  tested = rust.tested member;
in
if runTests then
  tested.override (old: {
    testPreRun = "${old.testPreRun or ""}\nexport COMMONTY_WINDOW=${window}";
  })
else
  member.build
