# The box that the unlock and release tests start from: installed with the real
# unlock and enrolled (tests/enrolled.nix does that once). Every test that
# starts from it must describe the same box and the same machines
{
  inputs,
  self,
  pkgs,
  pcrBank ? "sha256",
}:
let
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;
in
import ./installed.nix {
  inherit
    inputs
    self
    pkgs
    pcrBank
    ;
  unlock = true;
  fleet = {
    # the stand-in alerts service, on the same machine as the unlock one
    alertsUrl = "http://192.168.1.250:8001";
    releaseSources = [
      # a first place that is down, and the second that is not
      "http://192.168.1.250:81"
      "http://192.168.1.250"
    ];
    releaseCaches = [
      # releases published as flat files, and an ordinary cache
      "http://192.168.1.250"
      "http://192.168.1.250:5000"
    ];
    releaseKeys = [
      keys.snakeOilEd25519PublicKey
      keys.snakeOilPublicKey
    ];
  };
  boxModules = [
    {
      commonty.update = {
        window = null;
        # long enough for a good release's network to come up, with room
        deadline = 30;
        # the test says when
        interval = "1d";
        # a release switched to is not restarted into to prove it boots,
        # except where a test turns that on (tests/updates/rollout.py)
        proveBoot = false;
      };
      commonty.unlock.giveUp = 25;
    }
  ];
}
