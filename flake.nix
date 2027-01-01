{
  description = "Commonty: the operating system of a box";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";
    # the kernel alone (os/base/system/kernel.nix)
    kernel.url = "github:NixOS/nixpkgs/nixos-26.05";
    disko.url = "github:nix-community/disko/latest";
    disko.inputs.nixpkgs.follows = "nixpkgs";
    lanzaboote.url = "github:nix-community/lanzaboote/v1.2.0";
    lanzaboote.inputs.nixpkgs.follows = "nixpkgs";
    sops-nix.url = "github:Mic92/sops-nix";
    sops-nix.inputs.nixpkgs.follows = "nixpkgs";
    # the release the boxes run, whose code the mixed-release tests run beside
    # this tree's (docs/design/addresses.md, Mixed releases); nothing that
    # ships reads it. After each box release .github/release/released.py moves
    # it, the lock and tests/storage/released-package.nix
    released.url = "github:David-Bascom05/Commonty/v0.48";
    released.flake = false;
    # box release 0.48, the oldest whose game servers a test rebuilds
    # (tests/games/games-rebuild-vm.nix): stays while such servers are about
    games-made-by.url = "github:David-Bascom05/Commonty/v0.48";
    games-made-by.flake = false;
    # the controller that is live, which must open the state this tree's writes
    # (tests/default.nix, control-way-back). Changed on each deploy of a
    # controller, to its commit
    controller.url = "github:David-Bascom05/Commonty/71a1e50461e81e890c4ba809a9145b48c363d2b1";
    controller.flake = false;
  };

  outputs =
    { self, nixpkgs, ... }@inputs:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forSystems = nixpkgs.lib.genAttrs systems;
    in
    {
      lib = import ./os/base/box.nix { inherit inputs; };

      # every box that has been installed: fleet/boxes/<name>.json beside fleet/fleet.json
      nixosConfigurations =
        nixpkgs.lib.mapAttrs'
          (
            file: _:
            let
              name = nixpkgs.lib.removeSuffix ".json" file;
            in
            nixpkgs.lib.nameValuePair name (
              self.lib.mkBox {
                inherit name;
                fleet = nixpkgs.lib.importJSON ./fleet/fleet.json;
                facts = nixpkgs.lib.importJSON ./fleet/boxes/${file};
                secrets =
                  if builtins.pathExists ./fleet/secrets/${name}.yaml then ./fleet/secrets/${name}.yaml else null;
                # a box can say which commit it runs (nixos-version --json)
                modules = [ { system.configurationRevision = self.rev or null; } ];
              }
            )
          )
          (
            nixpkgs.lib.filterAttrs (file: _: nixpkgs.lib.hasSuffix ".json" file) (
              if builtins.pathExists ./fleet/boxes then builtins.readDir ./fleet/boxes else { }
            )
          );

      packages = forSystems (system: rec {
        commonty = nixpkgs.legacyPackages.${system}.callPackage ./core/cli/package.nix { };
        # the storage layer and its demo command (docs/design/storage.md)
        storage = nixpkgs.legacyPackages.${system}.callPackage ./core/storage/package.nix { };
        # accounts: the core rules, the users Worker and the client, natively built (docs/design/accounts.md)
        accounts = nixpkgs.legacyPackages.${system}.callPackage ./core/accounts/package.nix { };
        # mail: the rules, the sealed format, the box's fetcher (docs/design/email.md)
        mail = nixpkgs.legacyPackages.${system}.callPackage ./core/mail/package.nix { };
        # git: git-remote-commonty and commonty-git (docs/design/git.md)
        git = nixpkgs.legacyPackages.${system}.callPackage ./core/git/package.nix { };
        git-box = nixpkgs.legacyPackages.${system}.callPackage ./core/git/package.nix { forBox = true; };
        # tests only: the device's tools with the test agent (keys in files)
        git-testing = nixpkgs.legacyPackages.${system}.callPackage ./core/git/package.nix { testing = true; };
        # the users Worker as Cloudflare runs it: wasm and its JavaScript shim
        control-agent = nixpkgs.legacyPackages.${system}.callPackage ./core/control/package.nix { };
        control-worker = nixpkgs.legacyPackages.${system}.callPackage ./core/control/worker.nix { };
        accounts-worker = nixpkgs.legacyPackages.${system}.callPackage ./core/accounts/worker.nix { };
        # the app for Linux (docs/design/app.md); other systems build on GitHub
        commonty-app = nixpkgs.legacyPackages.${system}.callPackage ./app/package.nix { };
        # git.commonty.org's page, which boxes serve (docs/design/git.md, Pages)
        git-site = nixpkgs.legacyPackages.${system}.callPackage ./app/git-site.nix { };
        # the map's glyphs, made for the release's glyph pack (core/photos/glyphs)
        map-glyphs = nixpkgs.legacyPackages.${system}.callPackage ./core/photos/glyphs/package.nix { };
        default = commonty;
        # the stick `commonty stick` writes
        installer =
          (nixpkgs.lib.nixosSystem {
            inherit system;
            specialArgs = { inherit inputs; };
            modules = [ (import ./os/installer (nixpkgs.lib.importJSON ./fleet/fleet.json)) ];
          }).config.system.build.isoImage;
      }
      // nixpkgs.lib.optionalAttrs (system == "x86_64-linux") (
        let
          android = nixpkgs.legacyPackages.${system}.callPackage ./app/android.nix { };
        in
        {
          # the app for Android, unsigned (app/android.nix)
          android-apk = android.release;
          # the same for a TV whose Android is 32-bit
          android-tv-apk = android.tv;
          # the engine's small networks on a phone's processor (app/android.nix)
          android-nets = android.nets;
          # after changing app/android's dependencies (app/android.nix)
          android-deps-update = android.depsUpdate;
        }
      ));

      # regenerate Cargo.nix after changing Cargo.lock
      apps = forSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          # the app on made-up photos, with no network (tests/photos/preview)
          preview = {
            type = "app";
            program = pkgs.lib.getExe (
              pkgs.callPackage ./tests/photos/preview/run.nix {
                inherit (self.packages.${system}) commonty-app;
              }
            );
          };
          cargo-nix = {
            type = "app";
            program = pkgs.lib.getExe (
              pkgs.writeShellApplication {
                name = "cargo-nix";
                runtimeInputs = [
                  pkgs.crate2nix
                  pkgs.cargo
                ];
                text = ''
                  cd "$(git rev-parse --show-toplevel)" && crate2nix generate
                '';
              }
            );
          };
        }
      );

      checks = forSystems (
        system:
        import ./tests {
          inherit inputs self;
          pkgs = nixpkgs.legacyPackages.${system};
        }
      );

      formatter = forSystems (system: nixpkgs.legacyPackages.${system}.nixfmt);
    };
}
