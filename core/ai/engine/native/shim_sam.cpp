// Commonty's layer for SAM 2.1, Meta's model that finds the thing at a place in a picture (docs/design/photos.md,
// Selecting). Written from the paper and Meta's published code (Apache-2.0) as two ggml graphs: one reads the picture, once;
// one answers what is asked of it, quickly. The weights are read where they lie in Meta's own file, by a table of their
// places (src/sam/*.table), whose first line says how the model is built: nothing in the file is run or parsed.
//
// Every picture tensor here has its colours first: [channels, across, down, windows].
#include "ggml.h"
#include "ggml-alloc.h"
#include "ggml-backend.h"
#include "ggml-cpu.h"
#include "shim_log.h"
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <map>
#include <memory>
#include <sstream>
#include <string>
#include <vector>

namespace {

typedef struct ggml_tensor T;
typedef struct ggml_context C;

const int SIDE = 1024, GRID = 64, DIM = 256, MASK = 256;

struct free_ctx { void operator()(C * c) const { ggml_free(c); } };
struct free_buf { void operator()(ggml_backend_buffer * b) const { ggml_backend_buffer_free(b); } };
struct free_back { void operator()(ggml_backend * b) const { ggml_backend_free(b); } };
struct free_alloc { void operator()(ggml_gallocr * g) const { ggml_gallocr_free(g); } };

// how one size of the model is built
struct shape {
    int width, heads, places;  // colours and heads of the first stage, and the side of what it learned of places
    int blocks[4], all[3], squares[4];  // blocks in each stage, those that see the whole picture, the squares the rest see
    bool read(std::istream & in) {
        std::string word;
        in >> word >> width >> heads >> places;
        for (int & v : blocks) { in >> v; }
        for (int & v : all) { in >> v; }
        for (int & v : squares) { in >> v; }
        bool good = word == "shape" && !in.fail() && width > 0 && width <= 512 && heads > 0 && width % heads == 0 && places > 0 && places <= 64;
        for (int v : blocks) { good = good && v > 0 && v <= 64; }
        for (int v : squares) { good = good && v > 0 && v <= 64; }
        return good;
    }
    int depth() const { return blocks[0] + blocks[1] + blocks[2] + blocks[3]; }
};

}  // namespace

struct ce_sam {
    // let go in the other order: what is held in the backend before the backend
    std::unique_ptr<ggml_backend, free_back> back;
    std::unique_ptr<C, free_ctx> ctx;
    std::unique_ptr<ggml_backend_buffer, free_buf> buf;
    std::map<std::string, T *> w;
    shape is;
    std::vector<float> gauss;  // [2][128]
    T * where;                 // what each place of the picture is to the decoder
    T * place;                 // the same for the encoder
};

// A picture that was read. Its own memory, so many can be kept with one model.
struct ce_sam_read {
    std::unique_ptr<C, free_ctx> ctx;
    std::unique_ptr<ggml_backend_buffer, free_buf> buf;
    T * small; T * mid; T * large;
};

namespace {

T * get(const ce_sam * s, const std::string & name) {
    auto i = s->w.find(name);
    return i == s->w.end() ? nullptr : i->second;
}

// a layer by its name, its offset with it. All places in one long row: many small products one after another are slower
T * linear(C * c, const ce_sam * s, const std::string & n, T * x) {
    T * k = get(s, n + ".weight");
    T * y = ggml_add(c, ggml_mul_mat(c, k, ggml_reshape_2d(c, x, x->ne[0], x->ne[1] * x->ne[2] * x->ne[3])), get(s, n + ".bias"));
    return ggml_reshape_4d(c, y, k->ne[1], x->ne[1], x->ne[2], x->ne[3]);
}
T * norm(C * c, const ce_sam * s, const std::string & n, T * x, float eps) {
    return ggml_add(c, ggml_mul(c, ggml_norm(c, x, eps), get(s, n + ".weight")), get(s, n + ".bias"));
}

// cut into squares of `n`, the edge filled with nothing; and back
T * windows(C * c, T * x, int n) {
    const int64_t ch = x->ne[0], w = x->ne[1], h = x->ne[2], pw = (n - w % n) % n, ph = (n - h % n) % n;
    if (pw || ph) { x = ggml_pad(c, x, 0, pw, ph, 0); }
    const int64_t across = (w + pw) / n, down = (h + ph) / n;
    x = ggml_cont(c, ggml_permute(c, ggml_reshape_4d(c, x, ch * n, across, n, down), 0, 2, 1, 3));
    return ggml_reshape_4d(c, x, ch, n, n, across * down);
}
T * whole(C * c, T * x, int n, int64_t w, int64_t h) {
    const int64_t ch = x->ne[0], across = (w + n - 1) / n, down = (h + n - 1) / n;
    x = ggml_cont(c, ggml_permute(c, ggml_reshape_4d(c, x, ch * n, n, across, down), 0, 2, 1, 3));
    x = ggml_reshape_3d(c, x, ch, across * n, down * n);
    if (across * n == w && down * n == h) { return x; }
    return ggml_cont(c, ggml_view_3d(c, x, ch, w, h, x->nb[1], x->nb[2], 0));
}

// the largest of each four
T * halve(C * c, T * x) {
    x = ggml_cont(c, ggml_permute(c, x, 2, 0, 1, 3));
    x = ggml_pool_2d(c, x, GGML_OP_POOL_MAX, 2, 2, 2, 2, 0, 0);
    return ggml_cont(c, ggml_permute(c, x, 1, 2, 0, 3));
}

// q, k, v: [width, places, batch]
T * attend(C * c, T * q, T * k, T * v, int heads) {
    const int64_t d = q->ne[0] / heads, b = q->ne[2];
    auto split = [&](T * t) { return ggml_cont(c, ggml_permute(c, ggml_reshape_4d(c, t, d, heads, t->ne[1], b), 0, 2, 1, 3)); };
    T * out = ggml_flash_attn_ext(c, split(q), split(k), split(v), nullptr, 1.0f / std::sqrt((float) d), 0.0f, 0.0f);
    return ggml_reshape_3d(c, out, d * heads, q->ne[1], b);
}

// a picture twice as large, each place a layer of its own of 2 by 2 (the weights are laid out for it when they are read)
T * twice(C * c, const ce_sam * s, const std::string & n, T * x) {
    const int64_t w = x->ne[1], h = x->ne[2];
    T * k = get(s, n + ".weight");
    const int64_t out = k->ne[1] / 4;
    x = ggml_reshape_4d(c, ggml_mul_mat(c, k, x), out * 2, 2, w, h);
    x = ggml_reshape_3d(c, ggml_cont(c, ggml_permute(c, x, 0, 2, 1, 3)), out, w * 2, h * 2);
    return ggml_add(c, x, get(s, n + ".bias"));
}

// `i`: which block of all; `stage`: the stage it is in; `next`: it begins one after the first
T * block(C * c, const ce_sam * s, int i, int stage, bool next, T * x) {
    const std::string n = "image_encoder.trunk.blocks." + std::to_string(i) + ".";
    // the first block of a stage still has the last one's squares
    int side = s->is.squares[next ? stage - 1 : stage];
    for (int v : s->is.all) { if (i == v) { side = 0; } }
    const int heads = s->is.heads << stage;
    T * y = norm(c, s, n + "norm1", x, 1e-6f);
    T * past = next ? halve(c, linear(c, s, n + "proj", y)) : x;
    if (side) { y = windows(c, y, side); }
    const int64_t w = y->ne[1], h = y->ne[2], b = y->ne[3];
    T * qkv = linear(c, s, n + "attn.qkv", y);
    const int64_t d = qkv->ne[0] / 3;
    auto part = [&](int k) { return ggml_cont(c, ggml_view_4d(c, qkv, d, w, h, b, qkv->nb[1], qkv->nb[2], qkv->nb[3], k * d * sizeof(float))); };
    T * q = part(0);
    if (next) { q = halve(c, q); side /= 2; }
    const int64_t qw = q->ne[1], qh = q->ne[2];
    y = attend(c, ggml_reshape_3d(c, q, d, qw * qh, b), ggml_reshape_3d(c, part(1), d, w * h, b), ggml_reshape_3d(c, part(2), d, w * h, b), heads);
    y = ggml_reshape_4d(c, linear(c, s, n + "attn.proj", y), d, qw, qh, b);
    if (side) { y = whole(c, y, side, past->ne[1], past->ne[2]); }
    x = ggml_add(c, past, y);
    y = norm(c, s, n + "norm2", x, 1e-6f);
    y = linear(c, s, n + "mlp.layers.1", ggml_gelu_erf(c, linear(c, s, n + "mlp.layers.0", y)));
    return ggml_add(c, x, y);
}

// [1024, 1024, 3] in; what the decoder asks of it out, in three sizes
void encoder(C * c, const ce_sam * s, T * img, T ** small, T ** mid, T ** large) {
    T * x = ggml_conv_2d(c, get(s, "image_encoder.trunk.patch_embed.proj.weight"), img, 4, 4, 3, 3, 1, 1);
    x = ggml_cont(c, ggml_permute(c, x, 1, 2, 0, 3));
    x = ggml_add(c, ggml_add(c, x, get(s, "image_encoder.trunk.patch_embed.proj.bias")), s->place);
    T * ends[4];
    for (int stage = 0, i = 0; stage < 4; stage++) {
        for (int k = 0; k < s->is.blocks[stage]; k++) { x = block(c, s, i++, stage, stage > 0 && k == 0, x); }
        ends[stage] = x;
    }
    auto side = [&](int k, T * t) { return linear(c, s, "image_encoder.neck.convs." + std::to_string(k) + ".conv", t); };
    T * up = ggml_cont(c, ggml_permute(c, side(0, ends[3]), 2, 0, 1, 3));
    up = ggml_cont(c, ggml_permute(c, ggml_upscale(c, up, 2, GGML_SCALE_MODE_NEAREST), 1, 2, 0, 3));
    *small = ggml_add(c, ggml_add(c, side(1, ends[2]), up), get(s, "no_mem_embed"));
    *mid = linear(c, s, "sam_mask_decoder.conv_s1", side(2, ends[1]));
    *large = linear(c, s, "sam_mask_decoder.conv_s0", side(3, ends[0]));
}

T * attention(C * c, const ce_sam * s, const std::string & n, T * q, T * k, T * v) {
    return linear(c, s, n + ".out_proj", attend(c, linear(c, s, n + ".q_proj", q), linear(c, s, n + ".k_proj", k), linear(c, s, n + ".v_proj", v), 8));
}
T * head(C * c, const ce_sam * s, const std::string & n, T * x) {
    for (int i = 0; i < 3; i++) {
        x = linear(c, s, n + ".layers." + std::to_string(i), x);
        if (i < 2) { x = ggml_relu(c, x); }
    }
    return x;
}

// `said`: [256, n], the places asked about; `before`: an earlier answer as [256, 256], or null
void decoder(C * c, const ce_sam * s, const ce_sam_read * r, T * said, T * before, T ** masks, T ** sure, T ** there) {
    const std::string d = "sam_mask_decoder.", t = d + "transformer.", p = "sam_prompt_encoder.";
    T * dense = get(s, p + "no_mask_embed.weight");
    if (before) {
        // four places into one, twice: layers of 2 by 2 that do not overlap
        T * x = ggml_reshape_4d(c, before, MASK, MASK, 1, 1);
        for (int i = 0; i < 2; i++) {
            const std::string n = p + "mask_downscaling." + (i ? "3" : "0");
            x = ggml_cont(c, ggml_permute(c, ggml_conv_2d(c, get(s, n + ".weight"), x, 2, 2, 0, 0, 1, 1), 1, 2, 0, 3));
            x = norm(c, s, p + "mask_downscaling." + (i ? "4" : "1"), ggml_add(c, x, get(s, n + ".bias")), 1e-6f);
            x = ggml_gelu_erf(c, x);
            if (i == 0) { x = ggml_cont(c, ggml_permute(c, x, 2, 0, 1, 3)); }
        }
        dense = ggml_reshape_2d(c, linear(c, s, p + "mask_downscaling.6", x), DIM, GRID * GRID);
    }
    T * ask = ggml_concat(c, ggml_concat(c, get(s, d + "obj_score_token.weight"), get(s, d + "iou_token.weight"), 1), get(s, d + "mask_tokens.weight"), 1);
    ask = ggml_concat(c, ask, said, 1);
    T * q = ask;
    T * k = ggml_add(c, ggml_reshape_2d(c, r->small, DIM, GRID * GRID), dense);
    for (int i = 0; i < 2; i++) {
        const std::string n = t + "layers." + std::to_string(i) + ".";
        // the first is not told the places a second time, and keeps nothing of what it was given but through the attention
        T * a = i ? ggml_add(c, q, ask) : q;
        a = attention(c, s, n + "self_attn", a, a, q);
        q = norm(c, s, n + "norm1", i ? ggml_add(c, q, a) : a, 1e-5f);
        q = norm(c, s, n + "norm2", ggml_add(c, q, attention(c, s, n + "cross_attn_token_to_image", ggml_add(c, q, ask), ggml_add(c, k, s->where), k)), 1e-5f);
        T * m = linear(c, s, n + "mlp.layers.1", ggml_relu(c, linear(c, s, n + "mlp.layers.0", q)));
        q = norm(c, s, n + "norm3", ggml_add(c, q, m), 1e-5f);
        k = norm(c, s, n + "norm4", ggml_add(c, k, attention(c, s, n + "cross_attn_image_to_token", ggml_add(c, k, s->where), ggml_add(c, q, ask), q)), 1e-5f);
    }
    q = ggml_add(c, q, attention(c, s, t + "final_attn_token_to_image", ggml_add(c, q, ask), ggml_add(c, k, s->where), k));
    q = norm(c, s, t + "norm_final_attn", q, 1e-5f);
    T * up = ggml_reshape_3d(c, k, DIM, GRID, GRID);
    up = ggml_gelu_erf(c, norm(c, s, d + "output_upscaling.1", ggml_add(c, twice(c, s, d + "output_upscaling.0", up), r->mid), 1e-6f));
    up = ggml_gelu_erf(c, ggml_add(c, twice(c, s, d + "output_upscaling.3", up), r->large));
    up = ggml_reshape_2d(c, up, up->ne[0], MASK * MASK);
    auto token = [&](int i) { return ggml_cont(c, ggml_view_2d(c, q, DIM, 1, q->nb[1], i * q->nb[1])); };
    T * out = nullptr;
    for (int i = 0; i < 4; i++) {
        T * one = ggml_mul_mat(c, up, head(c, s, d + "output_hypernetworks_mlps." + std::to_string(i), token(2 + i)));
        out = out ? ggml_concat(c, out, one, 1) : one;
    }
    *masks = out;
    *sure = ggml_sigmoid(c, head(c, s, d + "iou_prediction_head", token(1)));
    *there = head(c, s, d + "pred_obj_score_head", token(0));
}

// Builds a graph, gives it room, lets `fill` put in what goes in, runs it. `build` returns what comes out.
template <typename B, typename F>
bool run(const ce_sam * s, int threads, B build, F fill, std::vector<T *> & outs, std::unique_ptr<C, free_ctx> & ctx, std::unique_ptr<ggml_gallocr, free_alloc> & room) {
    ctx.reset(ggml_init({ ggml_tensor_overhead() * 4096 + ggml_graph_overhead_custom(4096, false), nullptr, true }));
    if (!ctx) { return false; }
    outs = build(ctx.get());
    ggml_cgraph * g = ggml_new_graph_custom(ctx.get(), 4096, false);
    for (T * o : outs) { ggml_set_output(o); ggml_build_forward_expand(g, o); }
    room.reset(ggml_gallocr_new(ggml_backend_get_default_buffer_type(s->back.get())));
    if (!room || !ggml_gallocr_alloc_graph(room.get(), g)) { return false; }
    fill();
    if (ggml_backend_is_cpu(s->back.get())) { ggml_backend_cpu_set_n_threads(s->back.get(), threads); }
    return ggml_backend_graph_compute(s->back.get(), g) == GGML_STATUS_SUCCESS;
}

// what a place is to the model: waves of its two sums, x and y from 0 to 1
void waves(const ce_sam * s, float x, float y, float * out) {
    for (int i = 0; i < DIM / 2; i++) {
        const float v = 2.0f * (float) M_PI * ((2 * x - 1) * s->gauss[i] + (2 * y - 1) * s->gauss[DIM / 2 + i]);
        out[i] = std::sin(v);
        out[DIM / 2 + i] = std::cos(v);
    }
}

// the curve PyTorch enlarges by (bicubic, a = -0.75)
float cubic(float d) {
    const float a = -0.75f;
    d = std::fabs(d);
    return d <= 1 ? ((a + 2) * d - (a + 3)) * d * d + 1 : d < 2 ? (((d - 5) * d + 8) * d - 4) * a : 0.0f;
}

const char * POS = "image_encoder.trunk.pos_embed", * POSW = "image_encoder.trunk.pos_embed_window",
           * GAUSS = "sam_prompt_encoder.pe_layer.positional_encoding_gaussian_matrix";

bool starts(const std::string & a, const char * b) { return a.rfind(b, 0) == 0; }

}  // namespace

extern "C" {

void ce_sam_close(ce_sam * s) { delete s; }
void ce_sam_forget(ce_sam_read * r) { delete r; }

// `table`: how the model is built, then a line for each tensor: its name, where its numbers begin in the file, and its sizes, the last first (ggml's order)
ce_sam * ce_sam_open(const char * path, const char * table) {
    ce_quiet();
    try {
        std::unique_ptr<ce_sam> s(new ce_sam());
        std::unique_ptr<FILE, int (*)(FILE *)> f(std::fopen(path, "rb"), std::fclose);
        s->back.reset(ggml_backend_cpu_init());
        s->ctx.reset(ggml_init({ ggml_tensor_overhead() * 1024, nullptr, true }));
        if (!f || !s->back || !s->ctx) { return nullptr; }
        struct entry { std::string name; long at; T * t; size_t n; };
        std::vector<entry> all;
        std::istringstream lines(table);
        std::string line;
        std::getline(lines, line);
        { std::istringstream first(line); if (!s->is.read(first)) { return nullptr; } }
        const int wide = s->is.width, places = s->is.places;
        while (std::getline(lines, line)) {
            std::istringstream l(line);
            entry e{};
            int64_t ne[4] = { 1, 1, 1, 1 };
            l >> e.name >> e.at;
            for (int i = 0; i < 4 && l >> ne[i]; i++) {}
            e.n = (size_t) (ne[0] * ne[1] * ne[2] * ne[3]);
            const bool kernel = starts(e.name, "image_encoder.trunk.patch_embed.proj.w") || e.name == "sam_prompt_encoder.mask_downscaling.0.weight" || e.name == "sam_prompt_encoder.mask_downscaling.3.weight";
            const bool up = e.name == "sam_mask_decoder.output_upscaling.0.weight" || e.name == "sam_mask_decoder.output_upscaling.3.weight";
            if (up) { ne[0] = ne[3]; ne[1] = ne[2] * 4; ne[2] = ne[3] = 1; }                // see `twice`
            else if (!kernel && ne[0] == 1 && ne[1] == 1 && ne[3] > 1) { ne[0] = ne[2]; ne[1] = ne[3]; ne[2] = ne[3] = 1; }  // of one pixel: a layer
            if (e.name != POS && e.name != POSW && e.name != GAUSS) { e.t = s->w[e.name] = ggml_new_tensor_4d(s->ctx.get(), GGML_TYPE_F32, ne[0], ne[1], ne[2], ne[3]); }
            all.push_back(e);
        }
        s->where = ggml_new_tensor_2d(s->ctx.get(), GGML_TYPE_F32, DIM, GRID * GRID);
        s->place = ggml_new_tensor_3d(s->ctx.get(), GGML_TYPE_F32, wide, 256, 256);
        s->buf.reset(ggml_backend_alloc_ctx_tensors(s->ctx.get(), s->back.get()));
        if (!s->buf) { return nullptr; }
        std::vector<float> pos, window;
        for (const entry & e : all) {
            std::vector<float> v(e.n);
            if (std::fseek(f.get(), e.at, SEEK_SET) != 0 || std::fread(v.data(), 4, e.n, f.get()) != e.n) { return nullptr; }
            if (e.name == POS) { pos = v; }
            else if (e.name == POSW) { window = v; }
            else if (e.name == GAUSS) { s->gauss = v; }
            else if (starts(e.name, "sam_mask_decoder.output_upscaling.") && e.t->ne[1] > 1) {
                // [in][out][down][across] to [down][across][out][in]
                const size_t in = e.t->ne[0], out = e.t->ne[1] / 4;
                std::vector<float> u(e.n);
                for (size_t i = 0; i < in; i++) for (size_t o = 0; o < out; o++) for (size_t k = 0; k < 4; k++) { u[(k * out + o) * in + i] = v[(i * out + o) * 4 + k]; }
                ggml_backend_tensor_set(e.t, u.data(), 0, e.n * 4);
            } else { ggml_backend_tensor_set(e.t, v.data(), 0, e.n * 4); }
        }
        if (pos.size() != (size_t) wide * places * places || window.size() != (size_t) wide * 64 || s->gauss.size() != 256) { return nullptr; }
        std::vector<float> w(DIM * GRID * GRID);
        for (int y = 0; y < GRID; y++) for (int x = 0; x < GRID; x++) { waves(s.get(), (x + 0.5f) / GRID, (y + 0.5f) / GRID, &w[(size_t) (y * GRID + x) * DIM]); }
        ggml_backend_tensor_set(s->where, w.data(), 0, w.size() * 4);
        // the few places it learned made 256 by 256, and a pattern of eight by eight over it again and again
        float weigh[256][4]; int from[256];
        for (int i = 0; i < 256; i++) {
            const float at = (i + 0.5f) * places / 256 - 0.5f;
            from[i] = (int) std::floor(at) - 1;
            for (int k = 0; k < 4; k++) { weigh[i][k] = cubic(at - (float) (from[i] + k)); }
        }
        std::vector<float> full((size_t) wide * 256 * 256);
        auto in = [&](int i) { return i < 0 ? 0 : i >= places ? places - 1 : i; };
        for (int y = 0; y < 256; y++) for (int x = 0; x < 256; x++) for (int ch = 0; ch < wide; ch++) {
            float v = window[(size_t) (ch * 8 + y % 8) * 8 + x % 8];
            for (int j = 0; j < 4; j++) for (int i = 0; i < 4; i++) { v += weigh[y][j] * weigh[x][i] * pos[(size_t) (ch * places + in(from[y] + j)) * places + in(from[x] + i)]; }
            full[(size_t) (y * 256 + x) * wide + ch] = v;
        }
        ggml_backend_tensor_set(s->place, full.data(), 0, full.size() * 4);
        return s.release();
    } catch (...) { return nullptr; }
}

// `rgb`: 3 x 1024 x 1024, each colour by itself, already as the model wants its numbers
ce_sam_read * ce_sam_look(const ce_sam * s, const float * rgb, int threads) {
    try {
        std::unique_ptr<ce_sam_read> r(new ce_sam_read());
        r->ctx.reset(ggml_init({ ggml_tensor_overhead() * 4, nullptr, true }));
        if (!r->ctx) { return nullptr; }
        r->small = ggml_new_tensor_3d(r->ctx.get(), GGML_TYPE_F32, DIM, 64, 64);
        r->mid = ggml_new_tensor_3d(r->ctx.get(), GGML_TYPE_F32, 64, 128, 128);
        r->large = ggml_new_tensor_3d(r->ctx.get(), GGML_TYPE_F32, 32, 256, 256);
        r->buf.reset(ggml_backend_alloc_ctx_tensors(r->ctx.get(), s->back.get()));
        if (!r->buf) { return nullptr; }
        std::unique_ptr<C, free_ctx> ctx;
        std::unique_ptr<ggml_gallocr, free_alloc> room;
        std::vector<T *> outs;
        T * img = nullptr;
        const bool ok = run(s, threads, [&](C * c) {
            img = ggml_new_tensor_4d(c, GGML_TYPE_F32, SIDE, SIDE, 3, 1);
            ggml_set_input(img);
            std::vector<T *> o(3);
            encoder(c, s, img, &o[0], &o[1], &o[2]);
            return o;
        }, [&] { ggml_backend_tensor_set(img, rgb, 0, (size_t) 3 * SIDE * SIDE * 4); }, outs, ctx, room);
        if (!ok) { return nullptr; }
        ggml_backend_tensor_copy(outs[0], r->small);
        ggml_backend_tensor_copy(outs[1], r->mid);
        ggml_backend_tensor_copy(outs[2], r->large);
        return r.release();
    } catch (...) { return nullptr; }
}

// `n` places, x and y from 0 to 1, each with what it says: 0 not this, 1 this, 2 a box's first corner, 3 its last. `before`:
// 256 x 256 of an earlier answer, or null. Out: four answers of 256 x 256 (above 0: in it), how good each is, and whether there
// is anything. The first answer is for many places, the other three for one place, which may mean a part or the whole.
int ce_sam_ask(const ce_sam * s, const ce_sam_read * r, const float * xy, const int * say, int n, const float * before, int threads, float * masks, float * sure, float * there) {
    try {
        for (int i = 0; i < n; i++) { if (say[i] < 0 || say[i] > 3) { return 1; } }
        // the model was taught with one more that says nothing
        const int all = n + 1;
        std::vector<float> said((size_t) all * DIM), v(DIM);
        for (int i = 0; i < all; i++) {
            const std::string name = i == n ? "sam_prompt_encoder.not_a_point_embed.weight" : "sam_prompt_encoder.point_embeddings." + std::to_string(say[i]) + ".weight";
            ggml_backend_tensor_get(get(s, name), v.data(), 0, DIM * 4);
            float * o = &said[(size_t) i * DIM];
            if (i < n) { waves(s, xy[2 * i], xy[2 * i + 1], o); }
            for (int k = 0; k < DIM; k++) { o[k] = (i < n ? o[k] : 0) + v[k]; }
        }
        std::unique_ptr<C, free_ctx> ctx;
        std::unique_ptr<ggml_gallocr, free_alloc> room;
        std::vector<T *> outs;
        T * in = nullptr, * old = nullptr;
        const bool ok = run(s, threads, [&](C * c) {
            in = ggml_new_tensor_2d(c, GGML_TYPE_F32, DIM, all);
            ggml_set_input(in);
            if (before) { old = ggml_new_tensor_2d(c, GGML_TYPE_F32, MASK, MASK); ggml_set_input(old); }
            std::vector<T *> o(3);
            decoder(c, s, r, in, old, &o[0], &o[1], &o[2]);
            return o;
        }, [&] {
            ggml_backend_tensor_set(in, said.data(), 0, said.size() * 4);
            if (old) { ggml_backend_tensor_set(old, before, 0, (size_t) MASK * MASK * 4); }
        }, outs, ctx, room);
        if (!ok) { return 1; }
        ggml_backend_tensor_get(outs[0], masks, 0, (size_t) 4 * MASK * MASK * 4);
        ggml_backend_tensor_get(outs[1], sure, 0, 4 * 4);
        ggml_backend_tensor_get(outs[2], there, 0, 4);
        return 0;
    } catch (...) { return 1; }
}

}  // extern "C"
