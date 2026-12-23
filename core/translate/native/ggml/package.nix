# The translator's batch kernels (docs/design/translator.md, Batch kernels):
# llama.cpp at the version the translator is built from, patched. The GPU's on
# a software Vulkan driver against ggml's CPU result; the CPU's (`cpu = true`)
# built for Arm and run in an emulator against the arithmetic done again. They
# check the answers, never the speed.
{
  pkgs,
  lib,
  cpu ? false,
}:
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
      ./test-cpu-kernels.cpp
      ./0001-vulkan-mali-batch-kernels.patch
      ./0002-cpu-q6k-batch-kernel.patch
      ./0003-cpu-q4k-batch-kernel.patch
      ./0004-vulkan-mali-weight-layout.patch
    ];
  };
  common = {
    src = source;
    # the patches apply to llama.cpp's tree inside the package
    postUnpack = "sourceRoot=$sourceRoot/vendor/llama.cpp";
    patches = [
      "${here}/0001-vulkan-mali-batch-kernels.patch"
      "${here}/0002-cpu-q6k-batch-kernel.patch"
      "${here}/0003-cpu-q4k-batch-kernel.patch"
      "${here}/0004-vulkan-mali-weight-layout.patch"
    ];
    dontUseCmakeConfigure = true;
    installPhase = "touch $out";
  };
  arm = pkgs.pkgsCross.aarch64-multiplatform.stdenv;
in
if cpu then
  arm.mkDerivation (
    common
    // {
      name = "translate-kernels-cpu";
      nativeBuildInputs = [
        pkgs.cmake
        pkgs.ninja
      ];
      buildPhase = ''
        runHook preBuild
        llama=$PWD
        cmake -S ${here} -B $NIX_BUILD_TOP/out -G Ninja -DCMAKE_BUILD_TYPE=Release \
          -DCMAKE_SYSTEM_NAME=Linux -DCMAKE_SYSTEM_PROCESSOR=aarch64 \
          -DCMAKE_C_COMPILER=$CC -DCMAKE_CXX_COMPILER=$CXX \
          -DLLAMA=$llama -DKERNELS_GPU=OFF -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF \
          -DGGML_CPU_ARM_ARCH=armv8.6-a+dotprod+i8mm+fp16
        ninja -C $NIX_BUILD_TOP/out test-cpu-kernels
        runHook postBuild
      '';
      # not the check phase: Nix skips that when it builds for another machine
      installPhase = ''
        runHook preInstall
        ${pkgs.qemu-user}/bin/qemu-aarch64 -cpu max $NIX_BUILD_TOP/out/test-cpu-kernels
        touch $out
        runHook postInstall
      '';
    }
  )
else
  pkgs.stdenv.mkDerivation (
    common
    // {
      name = "translate-kernels";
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
        GGML_VK_COMMONTY=3 $t
        for tile in 2x4 1x8 4x4; do
          GGML_VK_COMMONTY=2 GGML_VK_COMMONTY_TILE=$tile $t --strict
        done
        runHook postCheck
      '';
    }
  )
