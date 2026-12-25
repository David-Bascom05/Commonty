# Stands in for the app's restore mode until the app carries it: the kiosk
# starts `commonty-app --restore-mode`, and this one only stays up
{ writeShellApplication, coreutils }:
writeShellApplication {
  name = "commonty-app";
  runtimeInputs = [ coreutils ];
  text = ''
    [ "''${1-}" = --restore-mode ] || { echo "usage: commonty-app --restore-mode" >&2; exit 2; }
    exec sleep infinity
  '';
}
