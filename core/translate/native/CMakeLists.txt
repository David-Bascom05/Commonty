# libcommonty_translate.so: the translator over a patched llama.cpp tree
# (package.nix applies ggml/*.patch):
#   cmake -S core/translate/native -B <out> -DLLAMA=<llama.cpp> -DGGML_VULKAN=ON
# Only its three functions are visible, so it cannot clash with another ggml.
cmake_minimum_required(VERSION 3.18)
project(commonty-translate CXX C)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(LLAMA "" CACHE PATH "llama.cpp's source, patched")
foreach(off BUILD_SHARED_LIBS LLAMA_BUILD_TESTS LLAMA_BUILD_EXAMPLES LLAMA_BUILD_TOOLS LLAMA_BUILD_SERVER LLAMA_BUILD_COMMON LLAMA_BUILD_APP LLAMA_BUILD_UI LLAMA_CURL LLAMA_OPENSSL GGML_OPENMP GGML_NATIVE)
  set(${off} OFF CACHE BOOL "" FORCE)
endforeach()
add_subdirectory(${LLAMA} llama EXCLUDE_FROM_ALL)
add_library(commonty_translate SHARED translate.cpp)
set_target_properties(commonty_translate PROPERTIES CXX_VISIBILITY_PRESET hidden)
target_link_libraries(commonty_translate PRIVATE llama)
target_link_options(commonty_translate PRIVATE -Wl,--exclude-libs,ALL -Wl,--gc-sections)
if(ANDROID)
  # Android 15 may load libraries in 16 KB pages
  target_link_options(commonty_translate PRIVATE -static-libstdc++ -Wl,-z,max-page-size=16384)
endif()
