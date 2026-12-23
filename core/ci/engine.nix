{
  lib,
  fetchzip,
  rustPlatform,
  pkg-config,
  openssl,
  # set in a VM test's package set (core/test-build)
  commontyTestBuild ? null,
}:
rustPlatform.buildRustPackage (rec {
  pname = "commonty-wrkflw";
  version = "0.9.0-7234f173";
  src = fetchzip {
    url = "https://codeload.github.com/bahdotsh/wrkflw/tar.gz/7234f17348c43e4f3a228798fcb98f8637687000";
    extension = "tar.gz";
    hash = "sha256-k57TtK8mtjz8Ahnns2nhx0Xj2cXN4eTrljBhrdav+W0=";
  };
  cargoLock.lockFile = "${src}/Cargo.lock";
  cargoBuildFlags = [ "-p" "wrkflw" "--no-default-features" ];
  nativeBuildInputs = [ pkg-config ];
  buildInputs = [ openssl ];
  # Upstream's full suite requires Docker/Podman/Kubernetes. Our CI guest VM
  # check exercises the actual pinned executable and its machine verdicts.
  doCheck = false;
  meta = {
    description = "Pinned, unmodified wrkflw workflow engine for Commonty guests";
    homepage = "https://github.com/bahdotsh/wrkflw";
    license = lib.licenses.mit;
    mainProgram = "wrkflw";
  };
}
# upstream's profile is fat LTO in one codegen unit: ten minutes of a test's
# build for an engine that runs one small job
// lib.optionalAttrs (commontyTestBuild != null) {
  CARGO_PROFILE_RELEASE_LTO = "false";
  CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16";
  CARGO_PROFILE_RELEASE_OPT_LEVEL = "1";
})
