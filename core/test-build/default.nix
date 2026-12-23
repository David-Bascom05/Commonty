# The build the VM tests' machines may use instead of the shipped one
# (docs/design/repository-ci.md, VM tests' builds): third-party crates at
# opt-level 1, every crate in 16 codegen units, no LTO, and one feature set for
# the crates the binaries share, so a job builds each once. It changes how
# fast the code is made and how fast it runs, never what it does: no feature
# below is one that tests, debugs or weakens anything.
#
# An overlay that only adds `commontyTestBuild`; core/rust.nix, core/ci's
# engine and the images read it. Nothing without it changes.
final: prev: {
  commontyTestBuild =
    let
      inherit (final) lib;
      cargo = import ../../Cargo.nix { pkgs = final; };
      inherit (cargo) internal;
      crates = internal.crates;
      members = lib.mapAttrs (_: m: m.packageId) cargo.workspaceMembers;
      # the app's window is built by Cargo, never by these tests: it does not
      # widen what the boxes' binaries are built with
      roots = lib.attrValues (removeAttrs members [ "commonty-app" ]);
      target = internal.makeDefaultTarget final.stdenv.hostPlatform // {
        test = false;
      };
      # each crate's features in one resolution of all the binaries, as a
      # Cargo workspace resolves them
      resolved = lib.foldl' (
        cache: packageId:
        internal.mergePackageFeatures {
          crateConfigs = crates;
          inherit packageId target;
          features = [ "default" ];
          featuresByPackageId = cache;
        }
      ) { } roots;
      # never spread from one binary to another: a crate that asks for one
      # itself keeps it, as when shipped
      unshared = f: builtins.match ".*(test|mock|fake|insecure|danger|hazmat|legacy|weak|debug).*" f != null;
      isMember = packageId: lib.elem packageId (lib.attrValues members);
      pin =
        dep:
        if isMember dep.packageId then
          dep
        else
          dep
          // {
            features = lib.unique (
              (dep.features or [ ]) ++ lib.filter (f: !(unshared f)) (resolved.${dep.packageId} or [ ])
            );
          };
      pinned = lib.mapAttrs (
        _: crate:
        crate
        // lib.optionalAttrs (crate ? dependencies) { dependencies = map pin crate.dependencies; }
        // lib.optionalAttrs (crate ? buildDependencies) {
          buildDependencies = map pin crate.buildDependencies;
        }
      ) crates;
      profile =
        attrs:
        attrs
        // {
          codegenUnits = 16;
        }
        // lib.optionalAttrs (!(members ? ${attrs.crateName})) {
          extraRustcOpts = (attrs.extraRustcOpts or [ ]) ++ [ "-C opt-level=1" ];
        };
    in
    {
      inherit resolved unshared;
      # this overlay with what is already resolved, for a package set made
      # apart (an image's guest)
      overlay = _: _: { inherit (final) commontyTestBuild; };
      # a workspace member of `workspace` (Cargo.nix, imported with its
      # sources and `overrides`) built this way
      build =
        workspace: overrides: packageId:
        (workspace.internal.builtRustCratesWithFeatures {
          inherit packageId;
          features = [ "default" ];
          crateConfigs = lib.mapAttrs (
            id: crate:
            # the member's own sources are this import's, its dependencies
            # pinned
            pinned.${id}
            // lib.optionalAttrs (workspace.internal.crates.${id} ? src) {
              inherit (workspace.internal.crates.${id}) src;
            }
          ) workspace.internal.crates;
          buildRustCrateForPkgsFunc =
            pkgs:
            let
              build = pkgs.buildRustCrate.override { defaultCrateOverrides = overrides; };
            in
            attrs: build (profile attrs);
          runTests = false;
        }).crates.${packageId};
    };
}
