# The probe of docs/design/translator-voice-live.md, over a llama.cpp source
# tree with core/translate/native/voice/llama applied:
#   cmake -S tests/translate/voice -B <out> -DLLAMA=<llama.cpp> -DCMAKE_BUILD_TYPE=Release
cmake_minimum_required(VERSION 3.18)
project(translate-voice-probe CXX C)
set(CMAKE_CXX_STANDARD 17)
set(LLAMA "" CACHE PATH "llama.cpp's source, patched")
foreach(off BUILD_SHARED_LIBS LLAMA_BUILD_TESTS LLAMA_BUILD_EXAMPLES LLAMA_BUILD_TOOLS LLAMA_BUILD_SERVER LLAMA_BUILD_COMMON LLAMA_BUILD_APP LLAMA_BUILD_UI)
  set(${off} OFF CACHE BOOL "" FORCE)
endforeach()
set(LLAMA_BUILD_MTMD ON CACHE BOOL "" FORCE)
set(MTMD_VIDEO OFF CACHE BOOL "" FORCE)
add_subdirectory(${LLAMA} llama)
add_executable(probe probe.cpp)
target_link_libraries(probe PRIVATE mtmd llama)
