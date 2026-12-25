# llama.cpp with our patches: what the translator is built from (../package.nix)
# and what the kernels' tests test (package.nix)
{ pkgs }:
{
  # llama.cpp's source comes inside this source package
  src = pkgs.fetchurl {
    url = "https://files.pythonhosted.org/packages/6c/50/e3eba8a25c3927659da15d80bdc3f5ce8692f4f7cda16eeabde5185e1164/llama_cpp_python-0.3.38.tar.gz";
    hash = "sha256-BXDJc2teKiObZR2hhocjjuun/CNp3N/Yy7AJ3BMh4j8=";
  };
  # the patches apply to llama.cpp's tree inside the package
  postUnpack = "sourceRoot=$sourceRoot/vendor/llama.cpp";
  patches = [
    ./0001-vulkan-mali-batch-kernels.patch
    ./0002-cpu-q6k-batch-kernel.patch
    ./0003-cpu-q4k-batch-kernel.patch
    ./0004-vulkan-mali-weight-layout.patch
    ./0005-android-no-debugger.patch
  ];
}
