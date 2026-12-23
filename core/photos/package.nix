{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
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
    lib.getAttrs [
      "commonty-photos-core"
      "commonty-photos-monty"
      "commonty-photos-codecs"
      "commonty-photos-render"
      "commonty-photos-store"
      "commonty-photos-import"
    ]
      (rust.workspace {
        commonty-photos-core = crate ./core [ ./core/tests ];
        commonty-photos-monty = crate ./monty [ ./monty/tests ];
        commonty-photos-codecs = crate ./codecs [ ./codecs/tests ];
        commonty-photos-render = crate ./render [ ./render/tests ./render/fonts ];
        commonty-photos-store = crate ./store [ ./store/tests ];
        commonty-photos-import = crate ./import [ ./import/tests ];
      }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-photos-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
  )
else
  members.commonty-photos-core.build
