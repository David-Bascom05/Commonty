#include "shim_dev.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>

namespace {
bool is_gpu(ggml_backend_dev_t d) {
    const auto t = ggml_backend_dev_type(d);
    return t == GGML_BACKEND_DEVICE_TYPE_GPU || t == GGML_BACKEND_DEVICE_TYPE_IGPU;
}
} // namespace

ggml_backend_dev_t ce_pick_gpu(int * ordinal, const char ** name) {
    // the app sets this when the card has failed it once: for the rest of the session the processor does it
    if (const char * cpu = std::getenv("COMMONTY_ENGINE_CPU"); cpu && *cpu && *cpu != '0') {
        if (ordinal) *ordinal = -1;
        if (name) *name = nullptr;
        return nullptr;
    }
    ggml_backend_dev_t best = nullptr;
    size_t best_memory = 0;
    bool best_discrete = false;
    int best_ordinal = -1, n = 0;
    for (size_t i = 0; i < ggml_backend_dev_count(); i++) {
        ggml_backend_dev_t d = ggml_backend_dev_get(i);
        if (!is_gpu(d)) continue;
        ggml_backend_dev_props p;
        ggml_backend_dev_get_props(d, &p);
        const bool discrete = p.type == GGML_BACKEND_DEVICE_TYPE_GPU;
        // a discrete card beats any integrated one; between the same kind, the one with more memory of its own
        const bool better = !best || (discrete && !best_discrete) || (discrete == best_discrete && p.memory_total > best_memory);
        if (better) {
            best = d;
            best_memory = p.memory_total;
            best_discrete = discrete;
            best_ordinal = n;
        }
        n++;
    }
    if (ordinal) *ordinal = best_ordinal;
    if (name) *name = best ? ggml_backend_dev_name(best) : nullptr;
    return best;
}

void ce_gpu_report(char * out, size_t cap) {
    std::string s;
    int ordinal = -1;
    const char * name = nullptr;
    ggml_backend_dev_t best = ce_pick_gpu(&ordinal, &name);
    for (size_t i = 0; i < ggml_backend_dev_count(); i++) {
        ggml_backend_dev_t d = ggml_backend_dev_get(i);
        ggml_backend_dev_props p;
        ggml_backend_dev_get_props(d, &p);
        const char * kind = p.type == GGML_BACKEND_DEVICE_TYPE_GPU ? "graphics card" : p.type == GGML_BACKEND_DEVICE_TYPE_IGPU ? "integrated graphics" : p.type == GGML_BACKEND_DEVICE_TYPE_CPU ? "processor" : "other";
        char line[512];
        std::snprintf(line, sizeof line, "%s%s: %s (%s), %zu MB of its own memory, %zu MB free%s\n", ggml_backend_dev_name(d), d == best ? " [used]" : "", p.description ? p.description : "?", kind, p.memory_total >> 20, p.memory_free >> 20, "");
        s += line;
    }
    if (!best) s += "no graphics device: the processor is used\n";
    std::snprintf(out, cap, "%s", s.c_str());
}
