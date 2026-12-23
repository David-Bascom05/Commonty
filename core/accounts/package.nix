{
  lib,
  pkgs,
  # the check runs every test of every crate; the package alone skips them
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  crate =
    dir: extra:
    lib.fileset.toSource {
      root = dir;
      fileset = lib.fileset.unions (
        [
          (dir + "/Cargo.toml")
          (dir + "/src")
        ]
        ++ extra
      );
    };
  members =
    lib.getAttrs [ "commonty-accounts-core" "commonty-accounts-guests" "commonty-accounts-worker" "commonty-accounts" "commonty-accounts-keys" "commonty-accounts-mail-test" ]
      (rust.workspace {
        commonty-accounts-core = crate ./core [ ./core/tests ];
        commonty-accounts-guests = crate ./guests [ ./guests/tests ];
        commonty-accounts-worker = crate ./worker [ ./worker/tests ];
        commonty-accounts = crate ./client [ ./client/tests ];
        commonty-accounts-keys = crate ./keys [ ./keys/tests ];
        commonty-accounts-mail-test = crate ./mailtest [ ./mailtest/tests ];
      }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-accounts-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path =
        if name == "commonty-accounts-mail-test" then
          # tests/mail.rs runs the mail Worker beside the users Worker, and
          # signs the first invite with an admin key ssh-keygen makes
          ((rust.tested m).override {
            testInputs = [ pkgs.openssh ];
            testPreRun = ''
              set -o pipefail
              export NODE=${pkgs.nodejs}/bin/node COMMONTY_MAIL_WORKER=${
                lib.fileset.toSource {
                  root = ../../workers;
                  # it imports ../status (docs/design/uptime.md)
                  fileset = lib.fileset.unions [
                    ../../workers/mail
                    ../../workers/status/beat.js
                    ../../workers/status/types.js
                  ];
                }
              }/mail
            '';
          }).test
        else
          (rust.tested m).test;
    }) members
  )
else
  pkgs.symlinkJoin {
    name = "commonty-accounts-0.1.0";
    paths = lib.mapAttrsToList (_: m: m.build) members;
  }
