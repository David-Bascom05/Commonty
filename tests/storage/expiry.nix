# Four boxes in three homes, two of them in the first, with signed time the
# test moves on: a copy repair let go while a recovery commit pinned it is
# retained, then gone once that commit's 90 days are over (tests/storage/expiry.py)
{ inputs, self }:
import ./storage.nix {
  inherit inputs self;
  thirdHome = [ "b2" ];
  signedTime = true;
}
