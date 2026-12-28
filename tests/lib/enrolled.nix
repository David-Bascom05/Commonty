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
        # nobody to tell; tests/updates/releases-now.py has the real one
        notice = 0;
        # long enough for a good release's network to come up, with room
        deadline = 20;
        # the test says when
        interval = "1d";
        # a release switched to is not restarted into to prove it boots,
        # except where a test turns that on (tests/updates/rollout.py)
        proveBoot = false;
        # a release a stranger signed is refused within a test step
        signatureRetries = [ 1 ];
      };
      commonty.unlock.giveUp = 15;
      # no one is at the menu
      boot.loader.timeout = pkgs.lib.mkForce 0;
      # restarted at once after a panic: nobody reads this screen for the box's
      # own 30 s (os/base/system/watchdog.nix). The last one counts
      boot.kernelParams = pkgs.lib.mkAfter [ "panic=1" ];
    }
    # a runaway, started only by tests/memory: it takes memory until it is
    # killed, as the box's own services are restarted and shed, sooner
    {
      commonty.shed.commonty-hog = {
        cover = "nothing: a test's runaway";
        restartSec = "2s";
        maxDelay = "10s";
        burst = 3;
      };
      systemd.services.commonty-hog = {
        description = "A runaway, for tests";
        # 4 MiB a tenth of a second, each page one word over and over
        serviceConfig.ExecStart = pkgs.writeScript "hog" ''
          #!${pkgs.python3Minimal}/bin/python3
          import time
          held = []
          while True:
              held.append(b"commonty" * (512 << 10))
              time.sleep(0.1)
        '';
      };
    }
  ];
}
