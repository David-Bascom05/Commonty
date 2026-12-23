# One box on the released 0.46, taken forward to this tree and back again
# (tests/storage/goback.py)
{ inputs, self }:
import ./storage.nix {
  inherit inputs self;
  flat = true;
  only = [ "a1" ];
  older = [ "a1" ];
  persist = true;
}
