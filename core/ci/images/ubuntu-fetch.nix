# fetchurl for Ubuntu's packages: a package from Ubuntu's snapshot service
# can also come from Launchpad's librarian, the same file checked by the same
# hash. snapshot.ubuntu.com answers 503 now and then (seen in vm.yml's runs
# and from the laptop), and an image fetches hundreds of packages, so one
# source alone fails a build every few runs. The output path does not change:
# a fixed-output path is its name and hash, and the name is still the first
# URL's file name.
{ lib, fetchurl }:
args:
let
  url = args.url or "";
  file = builtins.replaceStrings [ "%2b" "%2B" "%3a" "%3A" "%7e" "%7E" ] [ "+" "+" ":" ":" "~" "~" ] (baseNameOf url);
  debian = lib.hasPrefix "https://snapshot.ubuntu.com/ubuntu/" url && lib.hasSuffix ".deb" url;
in
fetchurl (
  if debian then
    removeAttrs args [ "url" ]
    // {
      urls = [
        url
        "https://launchpad.net/ubuntu/+archive/primary/+files/${file}"
      ];
    }
  else
    args
)
