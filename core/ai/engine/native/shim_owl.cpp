// Commonty's layer for OWLv2 (base), Google's model that finds what words name in a picture (docs/design/photos.md,
// Selecting). Written from the paper (Minderer and others, 2023) and the published description of its layers as two ggml
// graphs: one reads the picture, once; one a line of words. What they give is compared by src/owl.rs. The weights are read
// where they lie in Google's own file, by a table of their places (src/owl.table): nothing in the file is run or parsed.
#include "ggml.h"
#include "ggml-alloc.h"
#include "ggml-backend.h"
#include "ggml-cpu.h"
#include "shim_log.h"
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <map>
#include <memory>
#include <sstream>
#include <string>
#include <vector>

namespace {

typedef struct ggml_tensor T;
typedef struct ggml_context C;

const int PATCH = 16, WIDE = 768, SAID = 512, LONG = 16, LAYERS = 12, TAUGHT = 60, ROWS = 49408;
const float EPS = 1e-5f;

struct free_ctx { void operator()(C * c) const { ggml_free(c); } };
struct free_buf { void operator()(ggml_backend_buffer * b) const { ggml_backend_buffer_free(b); } };
struct free_back { void operator()(ggml_backend * b) const { ggml_backend_free(b); } };
struct free_alloc { void operator()(ggml_gallocr * g) const { ggml_gallocr_free(g); } };

std::FILE * open_file(const char * path) {
#ifdef _WIN32
    return _wfopen(std::filesystem::u8path(path).c_str(), L"rb");
#else
    return std::fopen(path, "rb");
#endif
}

}  // namespace

struct ce_owl {
    // let go in the other order: what is held in the backend before the backend
    std::unique_ptr<ggml_backend, free_back> back;
    std::unique_ptr<C, free_ctx> ctx;
    std::unique_ptr<ggml_backend_buffer, free_buf> buf;
    std::map<std::string, T *> w;
    std::vector<float> places;  // one for the whole, then 60 by 60: the size it was taught with
};

namespace {

T * get(const ce_owl * s, const std::string & name) { return s->w.at(name); }
T * linear(C * c, const ce_owl * s, const std::string & n, T * x) { return ggml_add(c, ggml_mul_mat(c, get(s, n + ".weight"), x), get(s, n + ".bias")); }
T * norm(C * c, const ce_owl * s, const std::string & n, T * x) { return ggml_add(c, ggml_mul(c, ggml_norm(c, x, EPS), get(s, n + ".weight")), get(s, n + ".bias")); }

// twelve layers, each looking at all places, or (`on`) at those before
T * layers(C * c, const ce_owl * s, const std::string & of, T * x, int heads, T * on) {
    const int64_t wide = x->ne[0], n = x->ne[1], d = wide / heads;
    for (int i = 0; i < LAYERS; i++) {
        const std::string l = of + std::to_string(i) + ".";
        T * y = norm(c, s, l + "layer_norm1", x);
        auto part = [&](const char * k) { return ggml_cont(c, ggml_permute(c, ggml_reshape_3d(c, linear(c, s, l + "self_attn." + k, y), d, heads, n), 0, 2, 1, 3)); };
        T * out = ggml_flash_attn_ext(c, part("q_proj"), part("k_proj"), part("v_proj"), on, 1.0f / std::sqrt((float) d), 0.0f, 0.0f);
        x = ggml_add(c, x, linear(c, s, l + "self_attn.out_proj", ggml_reshape_2d(c, out, wide, n)));
        y = ggml_gelu_quick(c, linear(c, s, l + "mlp.fc1", norm(c, s, l + "layer_norm2", x)));
        x = ggml_add(c, x, linear(c, s, l + "mlp.fc2", y));
    }
    return x;
}

T * head(C * c, const ce_owl * s, const std::string & n, T * x) {
    x = ggml_gelu_erf(c, linear(c, s, n + ".dense0", x));
    return linear(c, s, n + ".dense2", ggml_gelu_erf(c, linear(c, s, n + ".dense1", x)));
}

template <typename B, typename F>
bool run(const ce_owl * s, int threads, B build, F fill, std::vector<T *> & outs, std::unique_ptr<C, free_ctx> & ctx, std::unique_ptr<ggml_gallocr, free_alloc> & room) {
    ctx.reset(ggml_init({ ggml_tensor_overhead() * 1024 + ggml_graph_overhead_custom(1024, false), nullptr, true }));
    if (!ctx) { return false; }
    outs = build(ctx.get());
    ggml_cgraph * g = ggml_new_graph_custom(ctx.get(), 1024, false);
    for (T * o : outs) { ggml_set_output(o); ggml_build_forward_expand(g, o); }
    room.reset(ggml_gallocr_new(ggml_backend_get_default_buffer_type(s->back.get())));
    if (!room || !ggml_gallocr_alloc_graph(room.get(), g)) { return false; }
    fill();
    ggml_backend_cpu_set_n_threads(s->back.get(), threads);
    return ggml_backend_graph_compute(s->back.get(), g) == GGML_STATUS_SUCCESS;
}

// the curve PyTorch enlarges by (bicubic, a = -0.75)
float cubic(float d) {
    const float a = -0.75f;
    d = std::fabs(d);
    return d <= 1 ? ((a + 2) * d - (a + 3)) * d * d + 1 : d < 2 ? (((d - 5) * d + 8) * d - 4) * a : 0.0f;
}

// what each of the first `across` by `down` places of a square of `g` by `g` is to the model, the whole first
std::vector<float> places(const ce_owl * s, int g, int across, int down) {
    std::vector<float> out((size_t) WIDE * (across * down + 1));
    std::memcpy(out.data(), s->places.data(), WIDE * sizeof(float));
    std::vector<int> from(g);
    std::vector<float> much((size_t) g * 4);
    for (int i = 0; i < g; i++) {
        const float at = (i + 0.5f) * TAUGHT / g - 0.5f;
        from[i] = (int) std::floor(at) - 1;
        for (int k = 0; k < 4; k++) { much[i * 4 + k] = cubic(at - (float) (from[i] + k)); }
    }
    auto in = [](int i) { return i < 0 ? 0 : i >= TAUGHT ? TAUGHT - 1 : i; };
    for (int y = 0; y < down; y++) for (int x = 0; x < across; x++) {
        float * o = &out[(size_t) WIDE * (1 + y * across + x)];
        for (int j = 0; j < 4; j++) for (int i = 0; i < 4; i++) {
            const float m = much[y * 4 + j] * much[x * 4 + i];
            const float * p = &s->places[(size_t) WIDE * (1 + in(from[y] + j) * TAUGHT + in(from[x] + i))];
            for (int k = 0; k < WIDE; k++) { o[k] += m * p[k]; }
        }
    }
    return out;
}

}  // namespace

extern "C" {

void ce_owl_close(ce_owl * s) { delete s; }

// `table`: a line for each tensor: its name, where its numbers begin in the file, and its sizes in ggml's order. The large ones
// are kept in sixteen bits a number, which answers as the file's own do (eight lose a third of a weak answer, and are no quicker)
ce_owl * ce_owl_open(const char * path, const char * table) {
    ce_quiet();
    try {
        std::unique_ptr<ce_owl> s(new ce_owl());
        std::unique_ptr<FILE, int (*)(FILE *)> f(open_file(path), std::fclose);
        s->back.reset(ggml_backend_cpu_init());
        s->ctx.reset(ggml_init({ ggml_tensor_overhead() * 500, nullptr, true }));
        if (!f || !s->back || !s->ctx) { return nullptr; }
        struct entry { std::string name; long at; T * t; size_t n; };
        std::vector<entry> all;
        std::istringstream lines(table);
        for (std::string line; std::getline(lines, line);) {
            std::istringstream l(line);
            entry e{};
            int64_t ne[2] = { 1, 1 };
            l >> e.name >> e.at;
            for (int i = 0; i < 2 && l >> ne[i]; i++) {}
            e.n = (size_t) (ne[0] * ne[1]);
            const bool large = ne[1] > 4 && e.name != "say.embeddings.position_embedding.weight";
            if (e.name != "see.embeddings.position_embedding.weight") { e.t = s->w[e.name] = ggml_new_tensor_2d(s->ctx.get(), large ? GGML_TYPE_F16 : GGML_TYPE_F32, ne[0], ne[1]); }
            all.push_back(e);
        }
        s->buf.reset(ggml_backend_alloc_ctx_tensors(s->ctx.get(), s->back.get()));
        if (!s->buf) { return nullptr; }
        std::vector<ggml_fp16_t> half;
        for (const entry & e : all) {
            std::vector<float> v(e.n);
            if (std::fseek(f.get(), e.at, SEEK_SET) != 0 || std::fread(v.data(), 4, e.n, f.get()) != e.n) { return nullptr; }
            if (!e.t) { s->places = std::move(v); continue; }
            if (e.t->type == GGML_TYPE_F32) { ggml_backend_tensor_set(e.t, v.data(), 0, e.n * 4); continue; }
            half.resize(e.n);
            ggml_fp32_to_fp16_row(v.data(), half.data(), (int64_t) e.n);
            ggml_backend_tensor_set(e.t, half.data(), 0, e.n * sizeof(ggml_fp16_t));
        }
        if (s->places.size() != (size_t) WIDE * (TAUGHT * TAUGHT + 1)) { return nullptr; }
        return s.release();
    } catch (...) { return nullptr; }
}

// `patches`: `across` x `down` of them, each 16 by 16, its red, then its green, then its blue, already as the model wants its numbers. Out,
// for each: what it is to words (512), how that is moved and scaled (2), how much it is a thing (1), its box before it is
// placed (4)
int ce_owl_look(const ce_owl * s, const float * patches, int across, int down, int threads, float * out) {
    try {
        // it was taught with squares, a photo's short side filled with grey; the grey is left out, which answers as well
        const int g = across > down ? across : down;
        if (across < 1 || down < 1 || g < 8 || g > 64) { return 1; }
        const std::vector<float> where = places(s, g, across, down);
        std::unique_ptr<C, free_ctx> ctx;
        std::unique_ptr<ggml_gallocr, free_alloc> room;
        std::vector<T *> outs;
        T * in = nullptr, * at = nullptr;
        const int64_t n = (int64_t) across * down;
        const bool ok = run(s, threads, [&](C * c) {
            in = ggml_new_tensor_2d(c, GGML_TYPE_F32, 3 * PATCH * PATCH, n);
            at = ggml_new_tensor_2d(c, GGML_TYPE_F32, WIDE, n + 1);
            ggml_set_input(in);
            ggml_set_input(at);
            T * x = ggml_concat(c, get(s, "see.embeddings.class_embedding"), ggml_mul_mat(c, get(s, "see.embeddings.patch_embedding.weight"), in), 1);
            x = layers(c, s, "see.", norm(c, s, "see.pre_layernorm", ggml_add(c, x, at)), 12, nullptr);
            x = norm(c, s, "see.post_layernorm", x);
            T * whole = ggml_cont(c, ggml_view_2d(c, x, WIDE, 1, x->nb[1], 0));
            x = ggml_mul(c, ggml_cont(c, ggml_view_2d(c, x, WIDE, n, x->nb[1], x->nb[1])), whole);
            x = norm(c, s, "layer_norm", x);
            T * all = linear(c, s, "class_head.dense0", x);
            for (const char * k : { "class_head.logit_shift", "class_head.logit_scale" }) { all = ggml_concat(c, all, linear(c, s, k, x), 0); }
            all = ggml_concat(c, all, head(c, s, "objectness_head", x), 0);
            return std::vector<T *>{ ggml_concat(c, all, head(c, s, "box_head", x), 0) };
        }, [&] {
            ggml_backend_tensor_set(in, patches, 0, (size_t) n * 3 * PATCH * PATCH * 4);
            ggml_backend_tensor_set(at, where.data(), 0, where.size() * 4);
        }, outs, ctx, room);
        if (!ok) { return 1; }
        ggml_backend_tensor_get(outs[0], out, 0, (size_t) n * (SAID + 7) * 4);
        return 0;
    } catch (...) { return 1; }
}

// A line's 16 pieces, the one that ends it at `last`: 512 numbers
int ce_owl_words(const ce_owl * s, const int32_t * ids, int last, int threads, float * out) {
    try {
        for (int i = 0; i < LONG; i++) { if (ids[i] < 0 || ids[i] >= ROWS) { return 1; } }
        if (last < 0 || last >= LONG) { return 1; }
        std::unique_ptr<C, free_ctx> ctx;
        std::unique_ptr<ggml_gallocr, free_alloc> room;
        std::vector<T *> outs;
        T * in = nullptr, * on = nullptr;
        const bool ok = run(s, threads, [&](C * c) {
            in = ggml_new_tensor_1d(c, GGML_TYPE_I32, LONG);
            on = ggml_new_tensor_2d(c, GGML_TYPE_F16, LONG, LONG);
            ggml_set_input(in);
            ggml_set_input(on);
            T * x = ggml_add(c, ggml_get_rows(c, get(s, "say.embeddings.token_embedding.weight"), in), get(s, "say.embeddings.position_embedding.weight"));
            x = norm(c, s, "say.final_layer_norm", layers(c, s, "say.", x, 8, on));
            x = ggml_cont(c, ggml_view_2d(c, x, SAID, 1, x->nb[1], last * x->nb[1]));
            return std::vector<T *>{ ggml_mul_mat(c, get(s, "text_projection.weight"), x) };
        }, [&] {
            ggml_backend_tensor_set(in, ids, 0, LONG * 4);
            std::vector<ggml_fp16_t> m(LONG * LONG);
            for (int y = 0; y < LONG; y++) for (int x = 0; x < LONG; x++) { m[y * LONG + x] = ggml_fp32_to_fp16(x > y ? -INFINITY : 0.0f); }
            ggml_backend_tensor_set(on, m.data(), 0, m.size() * sizeof(ggml_fp16_t));
        }, outs, ctx, room);
        if (!ok) { return 1; }
        ggml_backend_tensor_get(outs[0], out, 0, SAID * 4);
        return 0;
    } catch (...) { return 1; }
}

}  // extern "C"
