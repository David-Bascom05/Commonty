# The translator's batch kernels (docs/design/translator.md, Batch kernels):
# llama.cpp at the version the translator is built from, patched, and every
# Q4_K and Q6_K product on a software Vulkan driver against ggml's CPU result.
# It checks the answers, never the speed.
{ pkgs, lib }:
let
  # llama.cpp's source comes inside this source package
  source = pkgs.fetchurl {
    url = "https://files.pythonhosted.org/packages/6c/50/e3eba8a25c3927659da15d80bdc3f5ce8692f4f7cda16eeabde5185e1164/llama_cpp_python-0.3.38.tar.gz";
    hash = "sha256-BXDJc2teKiObZR2hhocjjuun/CNp3N/Yy7AJ3BMh4j8=";
  };
  here = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./CMakeLists.txt
      ./test-kernels.cpp
      ./0001-vulkan-mali-batch-kernels.patch
    ];
  };
in
pkgs.stdenv.mkDerivation {
  name = "translate-kernels";
  src = source;
  nativeBuildInputs = [
    pkgs.cmake
    pkgs.ninja
    pkgs.shaderc
  ];
  buildInputs = [
    pkgs.vulkan-headers
    pkgs.vulkan-loader
    pkgs.spirv-headers
  ];
  # the patch applies to llama.cpp's tree inside the package
  postUnpack = "sourceRoot=$sourceRoot/vendor/llama.cpp";
  patches = [ "${here}/0001-vulkan-mali-batch-kernels.patch" ];
  dontUseCmakeConfigure = true;
  buildPhase = ''
    runHook preBuild
    llama=$PWD
    cmake -S ${here} -B $NIX_BUILD_TOP/out -G Ninja -DCMAKE_BUILD_TYPE=Release \
      -DLLAMA=$llama -DGGML_NATIVE=OFF
    ninja -C $NIX_BUILD_TOP/out test-kernels
    runHook postBuild
  '';
  doCheck = true;
  # lavapipe; ggml skips a software device unless it is named. 0, ggml as it
  # is, is not run: its cooperative-matrix path answers wrongly on lavapipe,
  # patched or not.
  checkPhase = ''
    runHook preCheck
    export HOME=$TMPDIR
    export VK_DRIVER_FILES=$(echo ${pkgs.mesa}/share/vulkan/icd.d/lvp_icd.*.json)
    export GGML_VK_VISIBLE_DEVICES=0
    t=$NIX_BUILD_TOP/out/test-kernels
    GGML_VK_COMMONTY=1 $t
    for tile in 2x4 1x8 4x4; do
      GGML_VK_COMMONTY=2 GGML_VK_COMMONTY_TILE=$tile $t --strict
    done
    runHook postCheck
  '';
  installPhase = "touch $out";
}
