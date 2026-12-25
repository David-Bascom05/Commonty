# A box joins a running fleet of four and another is removed from it, with the
# hourly read of the boxes list left as it is and nothing restarted
# (docs/design/transport.md, The boxes list, read again; tests/storage/joins.py)
{ inputs, self }:
import ./storage.nix {
  inherit inputs self;
  flat = true;
  fifth = true;
}
