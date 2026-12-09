# Rust through crate2nix: every crate, dependencies included, is its own
# derivation, so a change rebuilds only the crates it touches and the rest
# comes from the cache. The one Cargo.nix, at the root, is generated from the
# one Cargo.lock: after changing dependencies run `nix run .#cargo-nix` (the
# cargo-nix check fails until then).
{ pkgs, lib }:
let
  members = (builtins.fromTOML (builtins.readFile ../Cargo.toml)).workspace.members;
in
{
  # the workspace's members, each crate name -> its source, so files beside a
  # crate (package.nix) do not rebuild it
  workspace =
    sources:
    import ../Cargo.nix {
      inherit pkgs;
      defaultCrateOverrides =
        pkgs.defaultCrateOverrides
        # crate2nix reads reqwest's `dep:rustls` as its feature `rustls`, which
        # turns on aws-lc-rs through rustls; Cargo does not, and aws-lc-rs is
        # not in Cargo.lock: the crates build with ring only, as under Cargo
        // lib.genAttrs [ "reqwest" "rustls" "rustls-webpki" "tokio-rustls" "hyper-rustls" ] (
          _: attrs: { features = lib.filter (f: !(lib.hasInfix "aws" f)) (attrs.features or [ ]); }
        )
        // lib.mapAttrs (_: src: _: { inherit src; }) sources;
    };

  # a member with its unit and integration tests run; pipefail, as crate2nix
  # pipes each test into tee and would otherwise pass a failing test. The
  # crate is built in release mode, where overflow checks are off: they go
  # back on for the member under test, so an overflow fails the test as it
  # does under `cargo test` (its dependencies stay as built, and cached)
  tested =
    member:
    member.build.override (old: {
      runTests = true;
      testPreRun = "set -o pipefail";
      crateOverrides = old.crateOverrides // {
        ${member.packageId} =
          attrs:
          let
            o = (old.crateOverrides.${member.packageId} or (_: { })) attrs;
          in
          o
          // {
            extraRustcOpts = (o.extraRustcOpts or attrs.extraRustcOpts or [ ]) ++ [ "-C overflow-checks=on" ];
          };
      };
    });

  # the workspace as Cargo itself needs it, for the builds that go through
  # Cargo (the wasm Worker, the app's window): the manifests, the lock, every
  # member's sources and benches, and `extra`
  cargoSource =
    extra:
    lib.fileset.toSource {
      root = ../.;
      fileset = lib.fileset.unions (
        [
          ../Cargo.toml
          ../Cargo.lock
        ]
        ++ lib.concatMap (m: [
          (../. + "/${m}/Cargo.toml")
          (../. + "/${m}/src")
          # a [[bench]] named in a manifest must be there for Cargo to load it
          (lib.fileset.maybeMissing (../. + "/${m}/benches"))
        ]) members
        ++ extra
      );
    };

  # the crates Cargo.lock names that Cargo.nix does not have at the same
  # version and checksum, and the other way round: empty when Cargo.nix is current
  stale =
    cargoNix: lockFile:
    let
      lock = (builtins.fromTOML (builtins.readFile lockFile)).package;
      key =
        name: version: hash:
        "${name} ${version} ${hash}";
      fromLock = map (
        p:
        key p.name p.version (
          if p ? checksum then
            builtins.convertHash {
              hash = p.checksum;
              hashAlgo = "sha256";
              toHashFormat = "nix32";
            }
          else
            "local"
        )
      ) lock;
      fromNix =
        lib.mapAttrsToList (_: c: key c.crateName c.version (c.sha256 or "local"))
          (import cargoNix { inherit pkgs; }).internal.crates;
    in
    lib.subtractLists fromNix fromLock ++ lib.subtractLists fromLock fromNix;
}
