# Friends whole, over two made-up members (app/people/src/e2e/whole.rs): two devices' and
# two boxes' code, and the users Worker as Cloudflare runs it, in workerd, all on one
# made-up clock, so that a device may be off for a month. workerd is a test's tool only:
# nothing that ships has it. Nothing here can leave the build: it has no network, and
# what the Worker asks for outside is refused and fails the test (worker.mjs).
{ pkgs, lib }:
let
  rust = import ../../core/rust.nix { inherit pkgs lib; };
  # Cloudflare's own build of its runtime, by hash
  workerd = pkgs.stdenv.mkDerivation {
    pname = "workerd";
    version = "1.20261223.1";
    src = pkgs.fetchurl {
      url = "https://registry.npmjs.org/@cloudflare/workerd-linux-64/-/workerd-linux-64-1.20261223.1.tgz";
      hash = "sha512-zJVTrFy0KpVYHv3nxiOwHVgHs6a47PFPh2IFoQYDSHKVdqBmWQHYQl4ZSvDaEia0oR/Ek4Av8YTIZRRatn5HXA==";
    };
    nativeBuildInputs = [ pkgs.autoPatchelfHook ];
    buildInputs = [ pkgs.stdenv.cc.cc.lib ];
    dontStrip = true;
    installPhase = "install -Dm755 bin/workerd $out/bin/workerd";
  };
  programs = rust.testPrograms (rust.workspace { }) "commonty-app-people";
in
# (the crate's other tests run with the app's, app/package.nix)
pkgs.runCommand "friends-whole"
  {
    nativeBuildInputs = [
      pkgs.nodejs
      pkgs.openssh
      pkgs.util-linux
    ];
  }
  ''
    export HOME=$(mktemp -d) SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt RUST_BACKTRACE=1
    export WHOLE=${./.} WORKER=${
      pkgs.callPackage ../../core/accounts/worker.nix { }
    } WORKERD=${workerd}/bin/workerd
    export CLOCK=${pkgs.libfaketime}/lib/libfaketimeMT.so.1
    set -o pipefail
    for f in ${programs}/tests/*; do
      bash ${./run.sh} "$f" 2>&1 | tee -a log
    done
    mv log $out
  ''
