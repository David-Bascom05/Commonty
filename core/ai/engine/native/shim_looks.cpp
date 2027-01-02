// The two networks that put a picture and words in one space (docs/design/photos.md, Search by what is in a photo): SigLIP 2's, as
// core/looks/convert.py writes them. Both are the same plain encoder; the picture's ends in a layer that gathers its patches into
// one vector, the words' in the last of its places. The graph is made once and computed again for each picture or line.
#ifndef COMMONTY_NETS_ONLY
#include "shim_dev.h"
#endif
#include "shim_log.h"
#include "ggml-alloc.h"
#include "ggml-backend.h"
#include "ggml-cpu.h"
#include "ggml.h"
#include "gguf.h"
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <memory>
#include <string>
#include <vector>

namespace {

const float EPS = 1e-6f;
// no file this reads is larger in any of these, whatever it says
const uint32_t MOST_LAYERS = 64, MOST_WIDE = 4096, MOST_LONG = 4096;

struct File {
    std::FILE * f = nullptr;
    ~File() { if (f) std::fclose(f); }
};

std::FILE * open_file(const char * path) {
#ifdef _WIN32
    return _wfopen(std::filesystem::u8path(path).c_str(), L"rb");
#else
    return std::fopen(path, "rb");
#endif
}

bool seek(std::FILE * f, uint64_t at) {
#ifdef _WIN32
    return _fseeki64(f, (int64_t) at, SEEK_SET) == 0;
#else
    return fseeko(f, (off_t) at, SEEK_SET) == 0;
#endif
}

} // namespace

extern "C" {

struct ce_looks {
    File file;
    gguf_context * gguf = nullptr;
    // the tensors' shapes and, where they are read, their numbers
    ggml_context * shapes = nullptr;
    ggml_context * graph_of = nullptr;
    ggml_backend_t cpu = nullptr, gpu = nullptr;
    ggml_threadpool * pool = nullptr;
    ggml_backend_buffer_t weights = nullptr;
    ggml_backend_sched_t sched = nullptr;
    ggml_cgraph * graph = nullptr;
    ggml_tensor * in = nullptr, * out = nullptr;
    bool words = false, broken = false;
    uint32_t layers = 0, heads = 0, wide = 0, longest = 0, patch = 0;

    ~ce_looks() {
        if (sched) ggml_backend_sched_free(sched);
        if (weights) ggml_backend_buffer_free(weights);
        if (gpu) ggml_backend_free(gpu);
        if (cpu) ggml_backend_free(cpu);
        if (pool) ggml_threadpool_free(pool);
        if (graph_of) ggml_free(graph_of);
        if (shapes) ggml_free(shapes);
        if (gguf) gguf_free(gguf);
    }

    bool number(const char * key, uint32_t most, uint32_t & v) {
        const int64_t k = gguf_find_key(gguf, key);
        if (k < 0 || gguf_get_kv_type(gguf, k) != GGUF_TYPE_UINT32) return false;
        v = gguf_get_val_u32(gguf, k);
        return v > 0 && v <= most;
    }

    // a tensor of exactly this shape; any other is no file of ours
    ggml_tensor * get(const std::string & name, int64_t a, int64_t b = 1) {
        ggml_tensor * t = ggml_get_tensor(shapes, name.c_str());
        if (t && t->ne[0] == a && t->ne[1] == b && t->ne[2] == 1 && t->ne[3] == 1) return t;
        broken = true;
        return nullptr;
    }

    ggml_tensor * linear(ggml_context * c, const std::string & name, ggml_tensor * x, int64_t from, int64_t to) {
        ggml_tensor * w = get(name + ".weight", from, to), * b = get(name + ".bias", to);
        return broken ? x : ggml_add(c, ggml_mul_mat(c, w, x), b);
    }

    ggml_tensor * norm(ggml_context * c, const std::string & name, ggml_tensor * x) {
        ggml_tensor * w = get(name + ".weight", wide), * b = get(name + ".bias", wide);
        return broken ? x : ggml_add(c, ggml_mul(c, ggml_norm(c, x, EPS), w), b);
    }

    ggml_tensor * feed(ggml_context * c, const std::string & name, ggml_tensor * x) {
        return linear(c, name + "down", ggml_gelu(c, linear(c, name + "up", x, wide, wide * 4)), wide * 4, wide);
    }

    // `asks` looks at `x`, in `heads` parts
    ggml_tensor * look(ggml_context * c, const std::string & name, ggml_tensor * asks, ggml_tensor * x) {
        const int64_t each = wide / heads, n = asks->ne[1], m = x->ne[1];
        ggml_tensor * q = linear(c, name + "q", asks, wide, wide), * k = linear(c, name + "k", x, wide, wide), * v = linear(c, name + "v", x, wide, wide);
        if (broken) return asks;
        q = ggml_permute(c, ggml_reshape_3d(c, q, each, heads, n), 0, 2, 1, 3);
        k = ggml_permute(c, ggml_reshape_3d(c, k, each, heads, m), 0, 2, 1, 3);
        v = ggml_cont(c, ggml_permute(c, ggml_reshape_3d(c, v, each, heads, m), 1, 2, 0, 3));
        ggml_tensor * near = ggml_soft_max_ext(c, ggml_mul_mat(c, k, q), nullptr, 1.0f / std::sqrt((float) each), 0.0f);
        ggml_tensor * got = ggml_permute(c, ggml_mul_mat(c, v, near), 0, 2, 1, 3);
        return linear(c, name + "out", ggml_cont_2d(c, got, wide, n), wide, wide);
    }

    bool build() {
        ggml_init_params p = { ggml_tensor_overhead() * 4096 + ggml_graph_overhead_custom(4096, false), nullptr, true };
        graph_of = ggml_init(p);
        if (!graph_of) return false;
        ggml_context * c = graph_of;
        // the words' rows are looked up before, in the file: 250,000 of them, of which a line needs a few
        in = ggml_new_tensor_2d(c, GGML_TYPE_F32, words ? wide : 3 * patch * patch, longest);
        ggml_set_input(in);
        ggml_tensor * x = words ? in : linear(c, "patch", in, 3 * patch * patch, wide);
        ggml_tensor * places = get("places", wide, longest);
        if (broken) return false;
        x = ggml_add(c, x, places);
        for (uint32_t i = 0; i < layers && !broken; ++i) {
            const std::string l = std::to_string(i) + ".";
            ggml_tensor * y = norm(c, l + "norm1", x), * asks = y;
            if (words && i + 1 == layers) {
                // the vector is read at the last place: the others are only looked at
                const size_t last = (longest - 1) * x->nb[1];
                x = ggml_cont(c, ggml_view_2d(c, x, wide, 1, x->nb[1], last));
                asks = ggml_cont(c, ggml_view_2d(c, y, wide, 1, y->nb[1], last));
            }
            x = ggml_add(c, x, look(c, l, asks, y));
            x = ggml_add(c, x, feed(c, l, norm(c, l + "norm2", x)));
        }
        x = norm(c, "norm", x);
        if (words) {
            x = linear(c, "head", x, wide, wide);
        } else {
            ggml_tensor * probe = get("head.probe", wide);
            if (broken) return false;
            x = look(c, "head.", probe, x);
            x = ggml_add(c, x, feed(c, "head.", norm(c, "head.norm", x)));
        }
        if (broken) return false;
        out = x;
        ggml_set_output(out);
        graph = ggml_new_graph_custom(c, 4096, false);
        ggml_build_forward_expand(graph, out);
        return true;
    }

    // the numbers of every tensor the network uses, in the memory of what computes it
    bool load() {
        ggml_backend_buffer_type_t kind = ggml_backend_get_default_buffer_type(gpu ? gpu : cpu);
        const auto used = [](const ggml_tensor * t) { return std::strcmp(t->name, "rows") && std::strcmp(t->name, "pieces"); };
        const size_t align = ggml_backend_buft_get_alignment(kind);
        size_t size = align;
        for (ggml_tensor * t = ggml_get_first_tensor(shapes); t; t = ggml_get_next_tensor(shapes, t)) if (used(t)) size += GGML_PAD(ggml_backend_buft_get_alloc_size(kind, t), align);
        weights = ggml_backend_buft_alloc_buffer(kind, size);
        if (!weights) return false;
        ggml_backend_buffer_set_usage(weights, GGML_BACKEND_BUFFER_USAGE_WEIGHTS);
        ggml_tallocr place = ggml_tallocr_new(weights);
        for (ggml_tensor * t = ggml_get_first_tensor(shapes); t; t = ggml_get_next_tensor(shapes, t)) if (used(t) && ggml_tallocr_alloc(&place, t) != GGML_STATUS_SUCCESS) return false;
        std::vector<char> body;
        for (ggml_tensor * t = ggml_get_first_tensor(shapes); t; t = ggml_get_next_tensor(shapes, t)) {
            if (!t->buffer) continue;
            body.resize(ggml_nbytes(t));
            if (!part(t->name, 0, body.size(), body.data())) return false;
            ggml_backend_tensor_set(t, body.data(), 0, body.size());
        }
        return true;
    }

    bool part(const char * name, uint64_t from, size_t n, void * to) {
        const int64_t i = gguf_find_tensor(gguf, name);
        if (i < 0 || from + n > gguf_get_tensor_size(gguf, i)) return false;
        return seek(file.f, gguf_get_data_offset(gguf) + gguf_get_tensor_offset(gguf, i) + from) && std::fread(to, 1, n, file.f) == n;
    }
};

// Opens pictures.gguf or words.gguf. Null if it is not one of them.
ce_looks * ce_looks_open(const char * path, int use_gpu, int threads) {
    ce_quiet();
    auto l = std::make_unique<ce_looks>();
    l->file.f = open_file(path);
    if (!l->file.f) return nullptr;
    gguf_init_params p = { true, &l->shapes };
    l->gguf = gguf_init_from_file(path, p);
    if (!l->gguf || !l->shapes) return nullptr;
    const int64_t part = gguf_find_key(l->gguf, "looks.part");
    if (part < 0 || gguf_get_kv_type(l->gguf, part) != GGUF_TYPE_STRING) return nullptr;
    l->words = !std::strcmp(gguf_get_val_str(l->gguf, part), "words");
    if (!l->number("looks.layers", MOST_LAYERS, l->layers) || !l->number("looks.wide", MOST_WIDE, l->wide) || !l->number("looks.heads", l->wide, l->heads) || !l->number("looks.long", MOST_LONG, l->longest)) return nullptr;
    if (l->wide % l->heads || (!l->words && !l->number("looks.patch", 64, l->patch))) return nullptr;
    l->cpu = ggml_backend_cpu_init();
    if (!l->cpu) return nullptr;
    threads = std::max(1, std::min(threads, 64));
    ggml_threadpool_params tp = ggml_threadpool_params_default(threads);
    l->pool = ggml_threadpool_new(&tp);
    ggml_backend_cpu_set_n_threads(l->cpu, threads);
    if (l->pool) ggml_backend_cpu_set_threadpool(l->cpu, l->pool);
#ifdef COMMONTY_NETS_ONLY
    (void) use_gpu;
#else
    if (ggml_backend_dev_t d = use_gpu ? ce_pick_gpu(nullptr, nullptr) : nullptr) l->gpu = ggml_backend_dev_init(d, nullptr);
#endif
    if (!l->build() || !l->load()) return nullptr;
    ggml_backend_t all[2] = { l->gpu ? l->gpu : l->cpu, l->cpu };
    l->sched = ggml_backend_sched_new(all, nullptr, l->gpu ? 2 : 1, 4096, false, true);
    if (!l->sched || !ggml_backend_sched_alloc_graph(l->sched, l->graph)) return nullptr;
    return l.release();
}

void ce_looks_close(ce_looks * l) { delete l; }

// What the file is: 1 the words' network, 0 the pictures'; how many numbers go in (rows of `wide`, or patches) and come out
int ce_looks_is(ce_looks * l, int * wide, int * longest, int * patch) {
    *wide = (int) l->wide;
    *longest = (int) l->longest;
    *patch = (int) l->patch;
    return l->words;
}

// The bytes of the word pieces; with no room, how many there are
size_t ce_looks_pieces(ce_looks * l, uint8_t * out, size_t cap) {
    const int64_t i = gguf_find_tensor(l->gguf, "pieces");
    if (i < 0) return 0;
    const size_t n = gguf_get_tensor_size(l->gguf, i);
    if (!out) return n;
    return cap == n && l->part("pieces", 0, n, out) ? n : 0;
}

// A line's pieces (`longest` of them): their rows go in
int ce_looks_words(ce_looks * l, const int32_t * ids, int n, float * out) {
    ggml_tensor * rows = l->words ? ggml_get_tensor(l->shapes, "rows") : nullptr;
    if (!rows || n != (int) l->longest || rows->ne[0] != l->wide || rows->type != GGML_TYPE_Q8_0) return -1;
    const size_t each = ggml_row_size(rows->type, l->wide);
    std::vector<char> row(each);
    std::vector<float> in((size_t) n * l->wide);
    const auto spread = ggml_get_type_traits(rows->type)->to_float;
    for (int i = 0; i < n; ++i) {
        float * to = in.data() + (size_t) i * l->wide;
        // a line is padded with one and the same piece
        if (i > 0 && ids[i] == ids[i - 1]) { std::memcpy(to, to - l->wide, l->wide * sizeof(float)); continue; }
        if (ids[i] < 0 || ids[i] >= rows->ne[1] || !l->part("rows", (uint64_t) ids[i] * each, each, row.data())) return -1;
        spread(row.data(), to, l->wide);
    }
    ggml_backend_tensor_set(l->in, in.data(), 0, in.size() * sizeof(float));
    if (ggml_backend_sched_graph_compute(l->sched, l->graph) != GGML_STATUS_SUCCESS) return -1;
    ggml_backend_tensor_get(l->out, out, 0, l->wide * sizeof(float));
    return 0;
}

// A picture, cut into its patches: each its red, its green and its blue, from -1 to 1
int ce_looks_picture(ce_looks * l, const float * patches, size_t n, float * out) {
    if (l->words || n != (size_t) ggml_nelements(l->in)) return -1;
    ggml_backend_tensor_set(l->in, patches, 0, n * sizeof(float));
    if (ggml_backend_sched_graph_compute(l->sched, l->graph) != GGML_STATUS_SUCCESS) return -1;
    ggml_backend_tensor_get(l->out, out, 0, l->wide * sizeof(float));
    return 0;
}

} // extern "C"
