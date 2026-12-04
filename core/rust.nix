# Rust through crate2nix: every crate, dependencies included, is its own
# derivation, so a change rebuilds only the crates it touches and the rest
# comes from the cache. Cargo.nix is generated from Cargo.lock: after changing
# dependencies run `nix run .#cargo-nix` (the cargo-nix check fails until then).
{ pkgs, lib }:
{
  # cargoNix: the workspace's generated Cargo.nix
  # sources: crate name -> its source, so files beside the crate (package.nix,
  # Cargo.nix) do not rebuild it
  workspace =
    cargoNix: sources:
    import cargoNix {
      inherit pkgs;
      defaultCrateOverrides =
        pkgs.defaultCrateOverrides
        // lib.mapAttrs (_: src: _: { inherit src; }) sources;
    };

  # a member with its unit and integration tests run; pipefail, as crate2nix
  # pipes each test into tee and would otherwise pass a failing test
  tested =
    member:
    member.build.override {
      runTests = true;
      testPreRun = "set -o pipefail";
    };

  # the crates Cargo.lock names that Cargo.nix does not have at the same
  # version and checksum, and the other way round: empty when Cargo.nix is current
  stale =
    cargoNix: lockFile:
    let
      lock = (builtins.fromTOML (builtins.readFile lockFile)).package;
      key = name: version: hash: "${name} ${version} ${hash}";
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
      fromNix = lib.mapAttrsToList (_: c: key c.crateName c.version (c.sha256 or "local")) (
        import cargoNix { inherit pkgs; }
      ).internal.crates;
    in
    lib.subtractLists fromNix fromLock ++ lib.subtractLists fromLock fromNix;
}
