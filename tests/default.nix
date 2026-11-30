{
  inputs,
  self,
  pkgs,
}:
let
  # a test is <name>.nix (the machines) and <name>.py (what happens to them)
  vm =
    name:
    pkgs.testers.runNixOSTest {
      inherit name;
      imports = [ (import ./${name}.nix { inherit inputs self; }) ];
      testScript = builtins.readFile ./${name}.py;
      defaults.virtualisation.restrictNetwork = true;
    };
in
{
  access = vm "access";
}
