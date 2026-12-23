# libcommonty_translate.so for a phone (app/android.nix puts it in the APK):
# llama.cpp at the version the kernels' tests use, with our patches, built
# from source with the app's NDK
{
  pkgs,
  lib,
  ndk,
  abi ? "arm64-v8a",
  # minSdk in app/android/app/build.gradle.kts
  api ? "28",
}:
let
  kernels = import ./ggml/source.nix { inherit pkgs; };
in
pkgs.stdenv.mkDerivation {
  name = "commonty-translate-${abi}";
  inherit (kernels) src patches postUnpack;
  nativeBuildInputs = [
    pkgs.cmake
    pkgs.ninja
  ];
  dontUseCmakeConfigure = true;
  # the phone's library is the NDK's: nothing of this system belongs in it
  dontStrip = true;
  dontPatchELF = true;
  buildPhase = ''
    runHook preBuild
    cmake -S ${
      lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./CMakeLists.txt
          ./translate.cpp
        ];
      }
    } -B $NIX_BUILD_TOP/out -G Ninja -DCMAKE_BUILD_TYPE=Release -DLLAMA=$PWD \
      -DCMAKE_TOOLCHAIN_FILE=${ndk}/build/cmake/android.toolchain.cmake -DANDROID_ABI=${abi} -DANDROID_PLATFORM=android-${api} \
      -DGGML_VULKAN=ON -DVulkan_INCLUDE_DIR=${pkgs.vulkan-headers}/include -DVulkan_GLSLC_EXECUTABLE=${lib.getExe' pkgs.shaderc "glslc"} \
      -DSPIRV-Headers_DIR=${pkgs.spirv-headers}/share/cmake/SPIRV-Headers -DCMAKE_FIND_ROOT_PATH_MODE_PACKAGE=BOTH
    ninja -C $NIX_BUILD_TOP/out -j $NIX_BUILD_CORES commonty_translate
    runHook postBuild
  '';
  # only its three functions, and only the phone's own libraries
  doCheck = true;
  checkPhase = ''
    tc=${ndk}/toolchains/llvm/prebuilt/linux-x86_64/bin
    $tc/llvm-strip -o libcommonty_translate.so $NIX_BUILD_TOP/out/libcommonty_translate.so
    $tc/llvm-nm -D --defined-only libcommonty_translate.so | cut -d' ' -f3 | sort > found
    printf 'commonty_translate_%s\n' close line open | diff - found
    $tc/llvm-readelf -d libcommonty_translate.so | sed -n 's/.*NEEDED.*\[\(.*\)\]/\1/p' | sort > needs
    printf '%s.so\n' libc libdl libm libvulkan | diff - needs
  '';
  installPhase = "install -D -m755 libcommonty_translate.so $out/${abi}/libcommonty_translate.so";
}
