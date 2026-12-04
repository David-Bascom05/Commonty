# An enrolled box reporting to the alerts service, with a runaway service of
# its own (tests/lib/enrolled.nix)
{ inputs, self }:
{ pkgs, lib, ... }@args: import ../alerts/alerts.nix { inherit inputs self; } args
