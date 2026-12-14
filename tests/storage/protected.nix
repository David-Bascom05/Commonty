# Three boxes in three homes: enough independent homes for the account to
# become protected, and stay protected with a home gone (tests/storage/protected.py)
{ inputs, self }:
import ./storage.nix {
  inherit inputs self;
  only = [
    "a1"
    "b1"
    "b2"
  ];
  thirdHome = [ "b2" ];
}
