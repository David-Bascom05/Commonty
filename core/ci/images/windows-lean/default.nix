# The lean Windows image: windows-full's recipe with this directory's plan
# (plan.ps1, lean.ps1) and lock
{ pkgs, lib }:
import ../windows-full { inherit pkgs lib; lean = true; }
