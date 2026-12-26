// Which graphics card the engine uses, for Dictation, AI and Monty alike: the strongest, by memory of its own, and none if there is none (or this build has no
// graphics backend). Commonty's thin layer over ggml's device list.
#pragma once
#include "ggml-backend.h"
#include <cstddef>

// The device to use, or null for the processor. The discrete card with the most memory of its own, never the first just for being
// first, and never one that shares the computer's memory: that is not measured yet. `ordinal` is its place among the
// graphics devices (what whisper.cpp counts by); `name` is ggml's name for it ("Vulkan0").
ggml_backend_dev_t ce_pick_gpu(int * ordinal, const char ** name);

// Writes a line for each device ggml found, and says which one is picked, to `out` (NUL ended). For the report a person can ask for.
void ce_gpu_report(char * out, size_t cap);
