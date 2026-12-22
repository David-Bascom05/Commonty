# The batch kernels' correctness test (docs/design/translator.md, Batch
# kernels), over a llama.cpp source tree with this folder's patches applied:
#   cmake -S core/translate/native/ggml -B <out> -DLLAMA=<llama.cpp> -DCMAKE_BUILD_TYPE=Release
cmake_minimum_required(VERSION 3.18)
project(translate-kernels CXX C)
set(CMAKE_CXX_STANDARD 17)
set(LLAMA "" CACHE PATH "llama.cpp's source, patched")
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(GGML_VULKAN ON CACHE BOOL "" FORCE)
add_subdirectory(${LLAMA}/ggml ggml)
add_executable(test-kernels test-kernels.cpp)
target_link_libraries(test-kernels PRIVATE ggml ggml-cpu ggml-vulkan)
