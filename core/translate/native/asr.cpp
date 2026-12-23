// The translator's recogniser: Qwen3-ASR over llama.cpp, hearing a growing
// segment without starting over (docs/design/translator.md, Recognition). A
// program for the benchmark: one JSON request a line in, one answer a line
// out (src/engines/process.rs, recognise).
//
// What is kept from one step to the next, each only when its input is the
// same to the bit, so nothing is assumed about which audio is finished:
//  - the encoder's front end works on each second of audio alone, so a
//    finished second is computed once;
//  - attention spans 8 s windows and no further, so a finished window is too;
//  - the previous transcript is a draft, checked in one batch; the model's
//    own choice wins wherever they differ.
// The decoder's own state is not: rows computed in batches of other sizes
// round differently, and with 8-bit weights that has changed a word.
//
// --ahead gives up that exactness for speed (design, Frozen rows): a second's
// rows are frozen once that much audio follows it, and later audio then
// changes neither them nor the decoder's state up to them.
//
//   asr MODEL.gguf MMPROJ.gguf [--threads 4] [--gpu-layers 0] [--window 8]
//       [--left 0] [--ahead 0] [--plain] [--check]
//
// --ahead: seconds of audio a second's rows must have heard before they are
// frozen; 0 freezes nothing and hears as a full re-run does.
// --plain: nothing kept and llama.cpp's own encoder: the full re-run.
// --window: seconds of audio attention sees at once (1, 2, 4 or 8, the model's
// own). A shorter one leaves more finished, and hears differently.
// --left: seconds before its window that attention may also see.
// --check: each answer also says how far the rows heard are from that
// encoder's ("drift", the largest difference).
#include "ggml-alloc.h"
#include "ggml-backend.h"
#include "ggml-cpu.h"
#include "ggml.h"
#include "gguf.h"
#include "llama.h"
#include "mtmd-audio.h"
#include "mtmd-model.h"
#include "mtmd.h"
#include "nlohmann/json.hpp"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <map>
#include <memory>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

using json = nlohmann::json;
using tokens = std::vector<llama_token>;
using floats = std::vector<float>;

// a batch's choices take 0.6 MB a position of the GPU's memory
static constexpr int BATCH = 128;
static constexpr int CONTEXT = 768;
static constexpr int RATE = 16000;
// the session cuts a segment long before this
static constexpr size_t MOST_SAMPLES = 30 * RATE;
static constexpr size_t MOST_LINE = 4 << 20;

// the model's shape, as llama.cpp's graph for it has it (mtmd/models/qwen3a.cpp)
static constexpr int MELS = 128;
static constexpr int CHUNK = 100;       // mel frames the front end takes alone: 1 s
static constexpr int CHUNK_TOKENS = 13; // what comes of one
static constexpr int WINDOW = 800;      // mel frames attention spans: 8 s

static void wipe(void * p, size_t n) {
    volatile unsigned char * b = (volatile unsigned char *) p;
    while (n--) *b++ = 0;
}

template <class T> static void wipe(std::vector<T> & v) {
    wipe(v.data(), v.size() * sizeof(T));
    v.clear();
}

static bool same(const floats & a, const floats & b) {
    return a.size() == b.size() && std::memcmp(a.data(), b.data(), a.size() * sizeof(float)) == 0;
}

// The seconds of one window already frozen: their rows as the decoder takes
// them, and each attention layer's keys and values for them
struct Past {
    size_t seconds = 0;
    floats out;
    std::vector<std::vector<ggml_fp16_t>> k, v;
};

// The audio encoder's weights and its two graphs
struct Encoder {
    ggml_backend_t cpu = nullptr, gpu = nullptr;
    ggml_backend_buffer_t wide = nullptr;
    ggml_backend_sched_t sched = nullptr;
    ggml_context * weights = nullptr;
    ggml_threadpool_t pool = nullptr;
    int threads = 4;
    ggml_backend_buffer_t buffer = nullptr;
    std::vector<uint8_t> meta;
    int n_embd = 0, n_head = 0, n_layer = 0, n_out = 0;
    float eps = 0;
    // beside a graph's one input and output: what else to fill and to read
    std::vector<std::pair<ggml_tensor *, const std::vector<ggml_fp16_t> *>> feed;
    std::vector<std::pair<ggml_tensor *, std::vector<ggml_fp16_t> *>> take;

    ggml_tensor * w(const std::string & name) const {
        ggml_tensor * t = ggml_get_tensor(weights, name.c_str());
        if (!t) throw std::runtime_error("the model has no " + name);
        return t;
    }

    // The large matrices in the layout the GPU's own kernels multiply fastest,
    // if it has one (ggml/0004-vulkan-mali-weight-layout.patch)
    void keep_wide() {
        ggml_backend_dev_t dev = ggml_backend_get_device(gpu);
        auto get = (ggml_backend_dev_get_extra_bufts_t) ggml_backend_reg_get_proc_address(ggml_backend_dev_backend_reg(dev), "ggml_backend_dev_get_extra_bufts");
        ggml_backend_buffer_type_t * all = get ? get(dev) : nullptr;
        if (!all || !all[0]) return;
        std::vector<ggml_tensor *> large;
        size_t size = 0;
        const size_t align = ggml_backend_buft_get_alignment(all[0]);
        for (ggml_tensor * t = ggml_get_first_tensor(weights); t; t = ggml_get_next_tensor(weights, t)) {
            if (t->type != GGML_TYPE_Q8_0 || ggml_n_dims(t) != 2 || t->ne[1] < 64) continue;
            large.push_back(t);
            size += GGML_PAD(ggml_backend_buft_get_alloc_size(all[0], t), align);
        }
        // the front end's two large convolutions and its projection, as
        // matrices: a row for each channel that comes out
        for (const char * name : {"a.conv2d.2.weight", "a.conv2d.3.weight", "a.conv_out.weight"}) {
            const ggml_tensor * t = w(name);
            const int64_t out = t->ne[ggml_n_dims(t) - 1];
            ggml_tensor * flat = ggml_new_tensor_2d(weights, GGML_TYPE_Q8_0, ggml_nelements(t) / out, out);
            ggml_set_name(flat, (std::string("wide.") + name).c_str());
            large.push_back(flat);
            size += GGML_PAD(ggml_backend_buft_get_alloc_size(all[0], flat), align);
        }
        if (large.empty() || !(wide = ggml_backend_buft_alloc_buffer(all[0], size))) return;
        ggml_backend_buffer_set_usage(wide, GGML_BACKEND_BUFFER_USAGE_WEIGHTS);
        ggml_tallocr places = ggml_tallocr_new(wide);
        for (ggml_tensor * t : large)
            if (ggml_tallocr_alloc(&places, t) != GGML_STATUS_SUCCESS) throw std::runtime_error("no memory for the audio encoder");
    }

    void load(const char * path, int threads, bool use_gpu) {
        ggml_context * found = nullptr;
        gguf_init_params ip = {true, &found};
        gguf_context * file = gguf_init_from_file(path, ip);
        if (!file) throw std::runtime_error("no audio encoder");
        auto u32 = [&](const char * key) {
            const int64_t at = gguf_find_key(file, key);
            if (at < 0) throw std::runtime_error(std::string("the model has no ") + key);
            return (int) gguf_get_val_u32(file, at);
        };
        n_embd = u32("clip.audio.embedding_length");
        n_head = u32("clip.audio.attention.head_count");
        n_layer = u32("clip.audio.block_count");
        const int64_t at_eps = gguf_find_key(file, "clip.audio.attention.layer_norm_epsilon");
        if (at_eps < 0) throw std::runtime_error("the model has no layer norm epsilon");
        eps = gguf_get_val_f32(file, at_eps);

        cpu = ggml_backend_init_by_type(GGML_BACKEND_DEVICE_TYPE_CPU, nullptr);
        if (!cpu) throw std::runtime_error("no CPU backend");
        // a pool of threads of its own, as llama.cpp's encoder has
        this->threads = threads;
        ggml_threadpool_params tp = ggml_threadpool_params_default(threads);
        pool = ggml_threadpool_new(&tp);
        ggml_backend_cpu_set_threadpool(cpu, pool);
        if (use_gpu) gpu = ggml_backend_init_by_type(GGML_BACKEND_DEVICE_TYPE_GPU, nullptr);
        // a phone's is of the integrated kind
        if (use_gpu && !gpu) gpu = ggml_backend_init_by_type(GGML_BACKEND_DEVICE_TYPE_IGPU, nullptr);
        if (use_gpu && !gpu) throw std::runtime_error("no GPU");

        weights = ggml_init({ggml_tensor_overhead() * (size_t) (gguf_get_n_tensors(file) + 8), nullptr, true});
        for (ggml_tensor * t = ggml_get_first_tensor(found); t; t = ggml_get_next_tensor(found, t))
            ggml_set_name(ggml_dup_tensor(weights, t), ggml_get_name(t));
        if (gpu) keep_wide();
        buffer = ggml_backend_alloc_ctx_tensors(weights, gpu ? gpu : cpu);
        if (!buffer) throw std::runtime_error("no memory for the audio encoder");
        FILE * f = fopen(path, "rb");
        std::vector<char> bytes;
        for (int i = 0; f && i < gguf_get_n_tensors(file); i++) {
            ggml_tensor * t = w(gguf_get_tensor_name(file, i));
            bytes.resize(ggml_nbytes(t));
            const long at = (long) (gguf_get_data_offset(file) + gguf_get_tensor_offset(file, i));
            if (fseek(f, at, SEEK_SET) != 0 || fread(bytes.data(), 1, bytes.size(), f) != bytes.size())
                throw std::runtime_error("the audio encoder is cut short");
            ggml_backend_tensor_set(t, bytes.data(), 0, bytes.size());
            if (ggml_tensor * flat = ggml_get_tensor(weights, (std::string("wide.") + t->name).c_str())) {
                if (t->type != GGML_TYPE_F16) throw std::runtime_error("the front end is not in 16 bits");
                floats f((size_t) ggml_nelements(t));
                ggml_fp16_to_fp32_row((const ggml_fp16_t *) bytes.data(), f.data(), (int64_t) f.size());
                std::vector<char> q(ggml_nbytes(flat));
                ggml_quantize_chunk(flat->type, f.data(), q.data(), 0, flat->ne[1], flat->ne[0], nullptr);
                ggml_backend_tensor_set(flat, q.data(), 0, q.size());
            }
        }
        if (!f) throw std::runtime_error("no audio encoder");
        fclose(f);
        gguf_free(file);
        ggml_free(found);
        n_out = (int) w("mm.a.mlp.2.weight")->ne[1];

        std::vector<ggml_backend_t> backends;
        if (gpu) backends.push_back(gpu);
        backends.push_back(cpu);
        sched = ggml_backend_sched_new(backends.data(), nullptr, (int) backends.size(), 4096, false, true);
        meta.resize(ggml_tensor_overhead() * 4096 + ggml_graph_overhead_custom(4096, false));
    }

    ~Encoder() {
        if (sched) ggml_backend_sched_free(sched);
        if (weights) ggml_free(weights);
        if (buffer) ggml_backend_buffer_free(buffer);
        if (wide) ggml_backend_buffer_free(wide);
        if (gpu) ggml_backend_free(gpu);
        if (cpu) ggml_backend_free(cpu);
        if (pool) ggml_threadpool_free(pool);
    }

    template <class Build> floats run(const floats & in, int64_t ne0, int64_t ne1, Build build) {
        ggml_context * ctx = ggml_init({meta.size(), meta.data(), true});
        ggml_cgraph * graph = ggml_new_graph_custom(ctx, 4096, false);
        ggml_tensor * inp = ggml_new_tensor_2d(ctx, GGML_TYPE_F32, ne0, ne1);
        ggml_set_input(inp);
        ggml_tensor * out = build(ctx, inp);
        ggml_set_output(out);
        ggml_build_forward_expand(graph, out);
        for (auto & [t, _] : take) ggml_build_forward_expand(graph, t);
        ggml_backend_sched_reset(sched);
        // every time: llama.cpp's spectrogram, which shares this backend,
        // leaves it on one thread
        ggml_backend_cpu_set_n_threads(cpu, threads);
        if (!ggml_backend_sched_alloc_graph(sched, graph)) throw std::runtime_error("no memory for the audio");
        ggml_backend_tensor_set(inp, in.data(), 0, in.size() * sizeof(float));
        for (auto & [t, from] : feed) ggml_backend_tensor_set(t, from->data(), 0, ggml_nbytes(t));
        if (ggml_backend_sched_graph_compute(sched, graph) != GGML_STATUS_SUCCESS) throw std::runtime_error("the audio could not be heard");
        floats result(ggml_nelements(out));
        ggml_backend_tensor_get(out, result.data(), 0, result.size() * sizeof(float));
        for (auto & [t, to] : take) {
            const size_t had = to->size();
            to->resize(had + ggml_nelements(t));
            ggml_backend_tensor_get(t, to->data() + had, 0, ggml_nbytes(t));
        }
        feed.clear();
        take.clear();
        ggml_free(ctx);
        return result;
    }

    // one second of mel frames [CHUNK x MELS] into CHUNK_TOKENS rows
    floats front(const floats & mel) {
        return run(mel, CHUNK, MELS, [&](ggml_context * ctx, ggml_tensor * x) {
            x = ggml_reshape_4d(ctx, x, CHUNK, MELS, 1, 1);
            for (int i = 1; i <= 3; i++) {
                const std::string c = "a.conv2d." + std::to_string(i);
                if (ggml_tensor * flat = ggml_get_tensor(weights, ("wide." + c + ".weight").c_str())) {
                    // each place's 3 x 3 x channels, times the matrix
                    ggml_tensor * at = ggml_im2col(ctx, w(c + ".weight"), x, 2, 2, 1, 1, 1, 1, true, GGML_TYPE_F32);
                    const int64_t nx = at->ne[1], ny = at->ne[2];
                    x = ggml_mul_mat(ctx, flat, ggml_reshape_2d(ctx, at, at->ne[0], nx * ny));
                    x = ggml_cont(ctx, ggml_permute(ctx, ggml_reshape_3d(ctx, x, x->ne[0], nx, ny), 2, 0, 1, 3));
                } else {
                    x = ggml_conv_2d(ctx, w(c + ".weight"), x, 2, 2, 1, 1, 1, 1);
                }
                x = ggml_add(ctx, x, ggml_reshape_4d(ctx, w(c + ".bias"), 1, 1, x->ne[2], 1));
                x = ggml_gelu_erf(ctx, x);
            }
            x = ggml_cont(ctx, ggml_permute(ctx, x, 2, 0, 1, 3));
            x = ggml_reshape_2d(ctx, x, x->ne[0] * x->ne[1], x->ne[2] * x->ne[3]);
            ggml_tensor * flat = ggml_get_tensor(weights, "wide.a.conv_out.weight");
            x = ggml_mul_mat(ctx, flat ? flat : w("a.conv_out.weight"), x);
            ggml_tensor * p = w("a.position_embd.weight");
            return ggml_add(ctx, x, ggml_view_2d(ctx, p, p->ne[0], CHUNK_TOKENS, p->nb[1], 0));
        });
    }

    // Attention over one window's rows, and the projection into the decoder.
    // With `past`, `rows` are those after it: they attend to it and to each
    // other, and the first `freeze` of them are added to it.
    floats window(const floats & rows, Past * past = nullptr, int64_t freeze = 0) {
        const int64_t n = (int64_t) rows.size() / n_embd;
        const int64_t d_head = n_embd / n_head;
        const int64_t before = !past || past->k.empty() ? 0 : (int64_t) past->k[0].size() / (d_head * n_head);
        if (past) past->k.resize(n_layer), past->v.resize(n_layer);
        // the new keys and values come out a head at a time, and are kept so
        std::vector<std::vector<ggml_fp16_t>> fresh(past && freeze ? 2 * n_layer : 0);
        floats result = run(rows, n_embd, n, [&](ggml_context * ctx, ggml_tensor * x) {
            auto linear = [&](const std::string & name, ggml_tensor * v) {
                return ggml_add(ctx, ggml_mul_mat(ctx, w(name + ".weight"), v), w(name + ".bias"));
            };
            auto norm = [&](const std::string & name, ggml_tensor * v) {
                return ggml_add(ctx, ggml_mul(ctx, ggml_norm(ctx, v, eps), w(name + ".weight")), w(name + ".bias"));
            };
            for (int l = 0; l < n_layer; l++) {
                const std::string b = "a.blk." + std::to_string(l) + ".";
                ggml_tensor * cur = norm(b + "ln1", x);
                auto heads = [&](const char * name) {
                    ggml_tensor * t = ggml_reshape_3d(ctx, linear(b + name, cur), d_head, n_head, n);
                    return ggml_permute(ctx, t, 0, 2, 1, 3);
                };
                ggml_tensor * q = heads("attn_q");
                ggml_tensor * k = ggml_cast(ctx, heads("attn_k"), GGML_TYPE_F16);
                ggml_tensor * v = ggml_cast(ctx, heads("attn_v"), GGML_TYPE_F16);
                // [d_head, rows, heads]: the frozen rows' go in front
                auto with_past = [&](ggml_tensor * mine, std::vector<std::vector<ggml_fp16_t>> & kept, std::vector<ggml_fp16_t> * to) {
                    if (to) {
                        ggml_tensor * first = ggml_cont(ctx, ggml_view_3d(ctx, mine, d_head, freeze, n_head, mine->nb[1], mine->nb[2], 0));
                        ggml_set_output(first);
                        take.push_back({first, to});
                    }
                    if (!before) return mine;
                    ggml_tensor * old = ggml_new_tensor_3d(ctx, GGML_TYPE_F16, d_head, before, n_head);
                    ggml_set_input(old);
                    feed.push_back({old, &kept[l]});
                    return ggml_concat(ctx, old, mine, 1);
                };
                if (past) {
                    k = with_past(k, past->k, freeze ? &fresh[2 * l] : nullptr);
                    v = with_past(v, past->v, freeze ? &fresh[2 * l + 1] : nullptr);
                }
                cur = ggml_flash_attn_ext(ctx, q, k, v, nullptr, 1.0f / sqrtf((float) d_head), 0.0f, 0.0f);
                ggml_prec_set_acc(cur, GGML_PREC_F32);
                cur = ggml_reshape_2d(ctx, cur, cur->ne[0] * cur->ne[1], cur->ne[2] * cur->ne[3]);
                x = ggml_add(ctx, linear(b + "attn_out", cur), x);
                cur = ggml_gelu_erf(ctx, linear(b + "ffn_up", norm(b + "ln2", x)));
                x = ggml_add(ctx, x, linear(b + "ffn_down", cur));
            }
            x = norm("a.post_ln", x);
            return linear("mm.a.mlp.2", ggml_gelu_erf(ctx, linear("mm.a.mlp.1", x)));
        });
        // each head's frozen rows stay together: old then new, head by head
        for (size_t i = 0; i < fresh.size(); i++) {
            std::vector<ggml_fp16_t> & kept = i % 2 ? past->v[i / 2] : past->k[i / 2];
            std::vector<ggml_fp16_t> joined;
            joined.reserve(kept.size() + fresh[i].size());
            for (int h = 0; h < n_head; h++) {
                joined.insert(joined.end(), kept.begin() + h * before * d_head, kept.begin() + (h + 1) * before * d_head);
                joined.insert(joined.end(), fresh[i].begin() + h * freeze * d_head, fresh[i].begin() + (h + 1) * freeze * d_head);
            }
            wipe(kept);
            wipe(fresh[i]);
            kept = std::move(joined);
        }
        return result;
    }
};

// One position of the decoder's input: a token, or a row of the audio
struct Slot {
    llama_token token;
    floats row;
    bool operator==(const Slot & o) const { return token == o.token && same(row, o.row); }
};

struct Kept {
    floats in, out;
};

// The decoder's own rows for words, read from its file: words given as rows
// can share a batch with the audio
struct Words {
    FILE * file = nullptr;
    int64_t at = 0, width = 0, count = 0;
    ggml_type type = GGML_TYPE_COUNT;

    void open(const char * path) {
        ggml_context * found = nullptr;
        gguf_init_params ip = {true, &found};
        gguf_context * g = gguf_init_from_file(path, ip);
        const int64_t i = g ? gguf_find_tensor(g, "token_embd.weight") : -1;
        if (i < 0) throw std::runtime_error("the model has no words");
        const ggml_tensor * t = ggml_get_tensor(found, "token_embd.weight");
        width = t->ne[0], count = t->ne[1], type = t->type;
        at = (int64_t) (gguf_get_data_offset(g) + gguf_get_tensor_offset(g, i));
        gguf_free(g);
        ggml_free(found);
        file = fopen(path, "rb");
        const auto to_float = ggml_get_type_traits(type)->to_float;
        if (!file || (!to_float && type != GGML_TYPE_F32)) throw std::runtime_error("the model's words cannot be read");
    }

    floats row(llama_token t) const {
        std::vector<char> bytes(ggml_row_size(type, width));
        floats out((size_t) width);
        if (t < 0 || t >= count || fseeko(file, (off_t) (at + t * (int64_t) bytes.size()), SEEK_SET) != 0 || fread(bytes.data(), 1, bytes.size(), file) != bytes.size())
            throw std::runtime_error("a word is not in the model");
        if (type == GGML_TYPE_F32) memcpy(out.data(), bytes.data(), bytes.size());
        else ggml_get_type_traits(type)->to_float(bytes.data(), out.data(), width);
        return out;
    }

    ~Words() { if (file) fclose(file); }
};

struct Engine {
    llama_model * model = nullptr;
    Words words;
    llama_context * ctx = nullptr;
    mtmd_context * mtmd = nullptr;
    const llama_vocab * vocab = nullptr;
    // text and audio go in separate batches
    llama_batch_ext * batch = nullptr;
    int n_vocab = 0;
    bool full = false, check = false;
    // mel frames attention spans: WINDOW is what the model was trained with;
    // less is faster and hears differently
    int span = WINDOW;
    // and those before the window it may also look back at
    int left = 0;
    // seconds a second's rows hear beyond it before they are frozen; 0: never
    int ahead = 0;
    Encoder enc;
    mtmd_hparams audio_shape;
    std::unique_ptr<mtmd_audio_preprocessor_qwen3a> mel;
    tokens before_audio, after_audio;

    std::vector<Slot> held; // what the KV cache holds, in order
    std::map<size_t, Kept> fronts, windows;
    std::map<size_t, Past> pasts;
    tokens draft;
    std::array<double, 3> parts{}; // milliseconds: spectrogram, front end, attention

    // `zero`: the cache's numbers too, not only what it says it holds. That
    // takes tens of milliseconds, so it is left to the end of a segment.
    void forget_decoder(bool zero) {
        llama_memory_clear(llama_get_memory(ctx), zero);
        for (Slot & s : held) wipe(s.row);
        held.clear();
    }

    void forget() {
        forget_decoder(true);
        forget_heard();
    }

    void forget_heard() {
        for (auto * m : {&fronts, &windows}) {
            for (auto & [_, k] : *m) wipe(k.in), wipe(k.out);
            m->clear();
        }
        for (auto & [_, p] : pasts) {
            wipe(p.out);
            for (auto * m : {&p.k, &p.v})
                for (auto & layer : *m) wipe(layer);
        }
        pasts.clear();
        wipe(draft);
    }

    // the audio as the decoder's rows, keeping what cannot have changed
    std::vector<Slot> hear(const floats & samples, int & fronts_run, int & windows_run) {
        const double t0 = ggml_time_us() / 1000.0;
        mtmd_audio_preproc_out out = mel->preprocess(samples.data(), samples.size());
        if (out.entries.empty() || !mel->compute(out)) throw std::runtime_error("no spectrogram");
        const double t1 = ggml_time_us() / 1000.0;
        // every second of the segment through the front end, in order
        floats front_rows;
        size_t frames = 0, second = 0;
        for (const mtmd_image_f32 & e : out.entries) {
            const size_t n = (size_t) e.nx();
            const floats & all = e.get_ro_buf(); // [MELS][n]
            for (size_t at = 0; at < n; at += CHUNK, second++) {
                floats in((size_t) CHUNK * MELS, 0.0f);
                for (size_t m = 0; m < MELS; m++)
                    std::copy(all.begin() + m * n + at, all.begin() + m * n + std::min(n, at + CHUNK), in.begin() + m * CHUNK);
                Kept & k = fronts[second];
                if (!same(k.in, in)) k.out = enc.front(in), k.in = in, fronts_run++;
                front_rows.insert(front_rows.end(), k.out.begin(), k.out.end());
                wipe(in);
            }
            frames += n; // every entry but the last is a whole number of seconds
        }
        const double t2 = ggml_time_us() / 1000.0;
        // attention, a window at a time
        auto rows_of = [](size_t n) {
            const size_t tail = n % CHUNK;
            return n / CHUNK * CHUNK_TOKENS + (tail == 0 ? 0 : (((tail + 1) / 2 + 1) / 2 + 1) / 2);
        };
        std::vector<Slot> slots;
        for (size_t start = 0, w = 0; start < frames; start += span, w++) {
            if (ahead) {
                const size_t end = std::min(frames, start + span);
                const size_t n_rows = rows_of(end) - rows_of(start);
                Past & p = pasts[w];
                // whole seconds with `ahead` more whole seconds after them
                const size_t whole = (end - start) / CHUNK;
                const size_t now = std::max(p.seconds, whole > (size_t) ahead ? whole - ahead : 0);
                const floats rows_in(front_rows.begin() + (rows_of(start) + p.seconds * CHUNK_TOKENS) * enc.n_embd,
                                     front_rows.begin() + (rows_of(start) + n_rows) * enc.n_embd);
                const size_t fresh = (now - p.seconds) * CHUNK_TOKENS;
                const floats out = enc.window(rows_in, &p, (int64_t) fresh);
                windows_run++;
                for (const floats * part : {&std::as_const(p.out), &out})
                    for (size_t t = 0; t < part->size() / enc.n_out; t++)
                        slots.push_back({0, floats(part->begin() + t * enc.n_out, part->begin() + (t + 1) * enc.n_out)});
                p.out.insert(p.out.end(), out.begin(), out.begin() + fresh * enc.n_out);
                p.seconds = now;
                continue;
            }
            const size_t back = std::min(start, (size_t) left);
            const size_t first = rows_of(start - back), skip = rows_of(start) - first;
            const size_t n_tokens = rows_of(std::min(frames, start + span)) - rows_of(start);
            const floats rows_in(front_rows.begin() + first * enc.n_embd,
                                 front_rows.begin() + (first + skip + n_tokens) * enc.n_embd);
            Kept & k = windows[w];
            if (!same(k.in, rows_in)) k.out = enc.window(rows_in), k.in = rows_in, windows_run++;
            for (size_t t = skip; t < skip + n_tokens; t++)
                slots.push_back({0, floats(k.out.begin() + t * enc.n_out, k.out.begin() + (t + 1) * enc.n_out)});
        }
        parts = {t1 - t0, t2 - t1, ggml_time_us() / 1000.0 - t2};
        wipe(front_rows);
        for (auto & entry : out.entries) wipe(const_cast<float *>(entry.get_ro_buf().data()), entry.get_ro_buf().size() * sizeof(float));
        return slots;
    }

    // the same from llama.cpp's own encoder
    std::vector<Slot> hear_full(const floats & samples) {
        mtmd_bitmap * bitmap = mtmd_bitmap_init_from_audio(samples.size(), samples.data());
        mtmd_input_chunks * chunks = mtmd_input_chunks_init();
        const std::string marker = mtmd_default_marker();
        mtmd_input_text text = {marker.c_str(), marker.size(), false, true};
        const mtmd_bitmap * one = bitmap;
        if (mtmd_tokenize(mtmd, chunks, &text, &one, 1) != 0) throw std::runtime_error("the audio could not be cut");
        std::vector<Slot> slots;
        for (size_t i = 0; i < mtmd_input_chunks_size(chunks); i++) {
            const mtmd_input_chunk * c = mtmd_input_chunks_get(chunks, i);
            if (mtmd_input_chunk_get_type(c) != MTMD_INPUT_CHUNK_TYPE_AUDIO) continue;
            if (mtmd_encode_chunk(mtmd, c) != 0) throw std::runtime_error("the audio could not be heard");
            const float * embd = mtmd_get_output_embd(mtmd);
            for (size_t t = 0; t < mtmd_input_chunk_get_n_tokens(c); t++)
                slots.push_back({0, floats(embd + t * enc.n_out, embd + (t + 1) * enc.n_out)});
        }
        mtmd_input_chunks_free(chunks);
        mtmd_bitmap_free(bitmap);
        return slots;
    }

    // Evaluates `all` past what the cache already holds; returns the model's
    // choice after each position from index `first` on.
    tokens eval(const std::vector<Slot> & all, size_t first) {
        size_t keep = 0;
        while (keep < held.size() && keep < all.size() && held[keep] == all[keep]) keep++;
        keep = std::min(keep, first); // the choice after `first` needs its logits
        llama_memory_seq_rm(llama_get_memory(ctx), 0, (llama_pos) keep, -1);
        held.resize(keep);
        tokens choices;
        size_t at = keep;
        while (at < all.size()) {
            // in one batch where some of it is audio; as a full re-run has it,
            // audio and words apart
            bool mixed = false;
            const size_t end = std::min(all.size(), at + BATCH);
            for (size_t i = at; i < end; i++) mixed = mixed || !all[i].row.empty();
            if (full) mixed = false;
            const bool audio = !all[at].row.empty();
            llama_batch_ext_clear(batch);
            std::vector<floats> spelt;
            spelt.reserve(end - at);
            int n = 0;
            for (; at + n < end && (mixed || !all[at + n].row.empty() == audio); n++) {
                const Slot & slot = all[at + n];
                const floats * row = slot.row.empty() ? nullptr : &slot.row;
                if (mixed && !row) row = &spelt.emplace_back(words.row(slot.token));
                const int32_t i = row
                    ? llama_batch_ext_add_embd(batch, 0, {row->data(), 1, row->size()})
                    : llama_batch_ext_add_token(batch, 0, slot.token);
                // the model reads four places for a row of audio, all the same;
                // unset, they are whatever memory held and words are lost
                const llama_pos p = (llama_pos) (at + n);
                const llama_pos pos[GGML_MROPE_SECTIONS] = {p, p, p, p};
                if (i != n || !llama_batch_ext_set_pos(batch, i, pos) ||
                    !llama_batch_ext_set_output_logits(batch, i, at + n >= first))
                    throw std::runtime_error("the model's input could not be made");
            }
            if (llama_process(ctx, LLAMA_PROCESS_TYPE_DECODE, batch) != 0) {
                forget();
                throw std::runtime_error("the model could not go on");
            }
            for (int i = 0; i < n; i++) {
                if (at + i < first) continue;
                const float * l = llama_get_logits_ith(ctx, i);
                choices.push_back((llama_token) (std::max_element(l, l + n_vocab) - l));
            }
            at += n;
        }
        held = all;
        return choices;
    }

    json recognise(const floats & samples) {
        if (full) forget_heard();
        // as a full re-run starts (see the top of the file); frozen rows have
        // given that up, and their state is kept
        if (!ahead || full) forget_decoder(false);
        int fronts_run = 0, windows_run = 0;
        std::vector<Slot> all;
        for (llama_token t : before_audio) all.push_back({t, {}});
        const double t0 = ggml_time_us() / 1000.0;
        std::vector<Slot> heard = full ? hear_full(samples) : hear(samples, fronts_run, windows_run);
        const double t1 = ggml_time_us() / 1000.0;
        double first_ms = 0;
        double drift = 0;
        if (check) {
            const std::vector<Slot> whole = hear_full(samples);
            drift = whole.size() == heard.size() ? 0 : INFINITY;
            for (size_t i = 0; i < std::min(whole.size(), heard.size()); i++)
                for (size_t j = 0; j < heard[i].row.size(); j++)
                    drift = std::max(drift, (double) std::fabs(heard[i].row[j] - whole[i].row[j]));
        }
        for (Slot & s : heard) all.push_back(std::move(s));
        for (llama_token t : after_audio) all.push_back({t, {}});
        const size_t given = all.size();
        const size_t most = 32 + samples.size() / 1600;
        if (given + most + 1 > CONTEXT) throw std::runtime_error("longer than the context");

        tokens said;
        int checked = 0, made = 0;
        size_t from = 0; // where in the draft the next check starts
        for (;;) {
            const size_t offer = full || from >= draft.size() ? 0 : std::min(draft.size() - from, most - said.size());
            for (size_t i = 0; i < offer; i++) all.push_back({draft[from + i], {}});
            const tokens choices = eval(all, all.size() - offer - 1);
            if (first_ms == 0) first_ms = ggml_time_us() / 1000.0 - t1;
            size_t ok = 0;
            while (ok < offer && choices[ok] == draft[from + ok]) said.push_back(draft[from + ok++]);
            checked += (int) ok;
            all.resize(given + said.size());
            const llama_token next = choices[ok];
            if (llama_vocab_is_eog(vocab, next) || said.size() >= most) break;
            said.push_back(next);
            all.push_back({next, {}});
            made++;
            // where the old words go on after this one, check them again
            from += ok;
            const size_t near = std::min(draft.size(), from + 4);
            const auto found = std::find(draft.begin() + std::min(from, near), draft.begin() + near, next);
            from = found != draft.begin() + near ? (size_t) (found - draft.begin()) + 1 : draft.size();
        }
        draft = said;

        std::string answer;
        for (llama_token t : said) {
            char buf[256];
            const int n = llama_token_to_piece(vocab, t, buf, sizeof buf, 0, true);
            answer.append(buf, std::max(n, 0));
        }
        // "language Chinese<asr_text>words"
        const size_t mark = answer.find("<asr_text>");
        const std::string head = mark == std::string::npos ? "" : answer.substr(0, mark);
        std::string text = mark == std::string::npos ? answer : answer.substr(mark + 10);
        const size_t a = text.find_first_not_of(" \t\r\n"), z = text.find_last_not_of(" \t\r\n");
        text = a == std::string::npos ? "" : text.substr(a, z - a + 1);
        json lang = nullptr;
        if (head.find("language Chinese") != std::string::npos) lang = "zh";
        if (head.find("language English") != std::string::npos) lang = "en";
        json out = {{"text", text}, {"lang", lang}, {"audio", (int) (given - before_audio.size() - after_audio.size())},
                    {"fronts", fronts_run}, {"windows", windows_run}, {"checked", checked}, {"made", made}};
        if (check) out["drift"] = drift;
        if (!full) out["hear_ms"] = parts;
        out["ms"] = {t1 - t0, first_ms, ggml_time_us() / 1000.0 - t1 - first_ms};
        return out;
    }
};

static std::vector<uint8_t> unbase64(const std::string & s) {
    std::vector<uint8_t> out;
    out.reserve(s.size() / 4 * 3);
    uint32_t bits = 0;
    int have = 0;
    size_t end = s.size();
    while (end > 0 && s[end - 1] == '=') end--;
    for (size_t i = 0; i < end; i++) {
        const char c = s[i];
        int v = c >= 'A' && c <= 'Z' ? c - 'A' : c >= 'a' && c <= 'z' ? c - 'a' + 26
              : c >= '0' && c <= '9' ? c - '0' + 52 : c == '+' ? 62 : c == '/' ? 63 : -1;
        if (v < 0) throw std::runtime_error("pcm is not base64");
        bits = bits << 6 | (uint32_t) v;
        have += 6;
        if (have >= 8) out.push_back((uint8_t) (bits >> (have -= 8)));
    }
    return out;
}

// A line of at most MOST_LINE bytes; a longer one is read past and refused
static bool read_line(std::string & line, bool & too_long) {
    line.clear();
    too_long = false;
    int c;
    while ((c = getchar()) != EOF && c != '\n') {
        if (line.size() < MOST_LINE) line += (char) c;
        else too_long = true;
    }
    return c != EOF || !line.empty();
}

int main(int argc, char ** argv) {
    int threads = 4, gpu = 0;
    Engine e;
    for (int i = 3; i < argc; i++) {
        if (!strcmp(argv[i], "--plain")) e.full = true;
        else if (!strcmp(argv[i], "--check")) e.check = true;
        else if (!strcmp(argv[i], "--window") && i + 1 < argc) e.span = atoi(argv[++i]) * CHUNK; // a chunk is a second
        else if (!strcmp(argv[i], "--left") && i + 1 < argc) e.left = atoi(argv[++i]) * CHUNK;
        else if (!strcmp(argv[i], "--ahead") && i + 1 < argc) e.ahead = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--threads") && i + 1 < argc) threads = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--gpu-layers") && i + 1 < argc) gpu = atoi(argv[++i]);
    }
    if (argc < 3) { fprintf(stderr, "asr MODEL.gguf MMPROJ.gguf [--threads 4] [--gpu-layers 0] [--window 8] [--left 0] [--ahead 0] [--plain] [--check]\n"); return 1; }
    auto quiet = [](ggml_log_level, const char *, void *) {};
    if (e.span < CHUNK || e.span > WINDOW || WINDOW % e.span != 0 || e.left < 0 || e.ahead < 0 || (e.ahead && e.left)) {
        fprintf(stderr, "asr: --window is 1, 2, 4 or 8; --left and --ahead not below 0, and only one of them\n");
        return 1;
    }
    llama_log_set(quiet, nullptr);
    mtmd_log_set(quiet, nullptr);
    ggml_log_set(quiet, nullptr);
    ggml_backend_load_all();
    try {
        auto mp = llama_model_default_params();
        mp.n_gpu_layers = gpu;
        // the GPU has its own copy; what stays on the CPU (the words' rows) is read
        // from the file as it is needed, and can be let go of
        if (gpu > 0) mp.load_mode = LLAMA_LOAD_MODE_MMAP, mp.no_host = true;
        e.model = llama_model_load_from_file(argv[1], mp);
        if (!e.model) throw std::runtime_error("no model");
        auto cp = llama_context_default_params();
        cp.n_ctx = CONTEXT;
        cp.n_batch = cp.n_ubatch = BATCH;
        cp.n_threads = cp.n_threads_batch = threads;
        e.ctx = llama_init_from_model(e.model, cp);
        auto ap = mtmd_context_params_default();
        // llama.cpp's own encoder is only heard with --plain and --check;
        // otherwise it cuts the template below and goes
        const bool heard = e.full || e.check;
        ap.use_gpu = heard && gpu > 0;
        ap.n_threads = threads;
        ap.warmup = heard; // settles flash attention, as llama-server does
        e.mtmd = mtmd_init_from_file(argv[2], e.model, ap);
        if (!e.ctx || !e.mtmd) throw std::runtime_error("no model");
        e.enc.load(argv[2], threads, gpu > 0);
        e.words.open(argv[1]);
        e.vocab = llama_model_get_vocab(e.model);
        e.n_vocab = llama_vocab_n_tokens(e.vocab);
        if (e.enc.n_out != llama_model_n_embd_inp(e.model)) throw std::runtime_error("the encoder is another model's");

        e.audio_shape.audio_sample_rate = RATE;
        e.audio_shape.audio_n_fft = e.audio_shape.audio_window_len = 400;
        e.audio_shape.audio_hop_len = 160;
        e.audio_shape.n_mel_bins = MELS;
        e.mel = std::make_unique<mtmd_audio_preprocessor_qwen3a>(e.audio_shape, e.enc.sched);
        e.mel->initialize();
        e.batch = llama_batch_ext_init(e.ctx);

        // the words the model's template puts around the audio
        const std::string m = mtmd_default_marker();
        const std::string ask = "<|im_start|>user\n" + m + "<|im_end|>\n<|im_start|>assistant\n";
        const floats silence(RATE, 0.0f);
        mtmd_bitmap * bitmap = mtmd_bitmap_init_from_audio(silence.size(), silence.data());
        mtmd_input_chunks * chunks = mtmd_input_chunks_init();
        mtmd_input_text text = {ask.c_str(), ask.size(), true, true};
        const mtmd_bitmap * one = bitmap;
        if (mtmd_tokenize(e.mtmd, chunks, &text, &one, 1) != 0) throw std::runtime_error("the template could not be cut");
        tokens * side = &e.before_audio;
        for (size_t i = 0; i < mtmd_input_chunks_size(chunks); i++) {
            const mtmd_input_chunk * c = mtmd_input_chunks_get(chunks, i);
            if (mtmd_input_chunk_get_type(c) == MTMD_INPUT_CHUNK_TYPE_AUDIO) { side = &e.after_audio; continue; }
            size_t n;
            const llama_token * t = mtmd_input_chunk_get_tokens_text(c, &n);
            side->insert(side->end(), t, t + n);
        }
        mtmd_input_chunks_free(chunks);
        mtmd_bitmap_free(bitmap);
        if (!heard) mtmd_free(e.mtmd), e.mtmd = nullptr;
        // So the first requests are not slower: a GPU compiles its programs
        // when a batch of a new size first needs them.
        for (int n : {1, 2, 4, 8, 16, 24, 32, 64, BATCH}) {
            for (int first : {0, n - 1}) {
                std::vector<Slot> all((size_t) n, Slot{e.before_audio.at(0), {}});
                for (int i = 0; i < n / 2; i++) all[(size_t) i].row = e.words.row(e.before_audio.at(0));
                e.eval(all, (size_t) first);
                e.forget();
            }
        }
        for (int seconds : {1, 3, 5}) {
            e.recognise(floats(seconds * RATE, 0.0f));
            e.forget();
        }
    } catch (const std::exception & x) {
        fprintf(stderr, "asr: %s\n", x.what());
        return 1;
    }

    std::cout << json{{"ready", true}}.dump() << std::endl;

    std::vector<int16_t> pcm;
    pcm.reserve(MOST_SAMPLES);
    json segment = nullptr;
    std::string line;
    bool too_long;
    while (read_line(line, too_long)) {
        try {
            if (too_long) throw std::runtime_error("the request is too long");
            const json q = json::parse(line);
            const json & s = q.at("segment");
            if (!s.is_number_unsigned()) throw std::runtime_error("segment is not a number");
            if (s != segment) {
                wipe(pcm);
                e.forget();
                segment = s;
            }
            const json & f = q.at("from");
            if (!f.is_number_unsigned() || f.get<uint64_t>() > pcm.size()) throw std::runtime_error("from is past the audio held");
            std::vector<uint8_t> bytes = unbase64(q.at("pcm").get_ref<const std::string &>());
            const size_t from = (size_t) f.get<uint64_t>(), n = bytes.size() / 2;
            if (bytes.size() % 2 || from + n > MOST_SAMPLES) throw std::runtime_error("more audio than a segment holds");
            if (from < pcm.size()) {
                // what was heard is being replaced: nothing from it may stay
                e.forget();
                wipe(pcm.data() + from, (pcm.size() - from) * sizeof(int16_t));
            }
            pcm.resize(from);
            for (size_t i = 0; i < n; i++) pcm.push_back((int16_t) (bytes[2 * i] | bytes[2 * i + 1] << 8));
            wipe(bytes);
            floats samples(pcm.size());
            for (size_t i = 0; i < pcm.size(); i++) samples[i] = pcm[i] / 32768.0f;
            const json a = pcm.empty() ? json{{"text", ""}, {"lang", nullptr}} : e.recognise(samples);
            wipe(samples);
            std::cout << a.dump(-1, ' ', false, json::error_handler_t::replace) << std::endl;
        } catch (const std::exception & x) {
            std::cout << json{{"error", x.what()}}.dump(-1, ' ', false, json::error_handler_t::replace) << std::endl;
        }
    }
    wipe(pcm);
    e.forget();
    llama_batch_ext_free(e.batch);
    if (e.mtmd) mtmd_free(e.mtmd);
    llama_free(e.ctx);
    llama_model_free(e.model);
    return 0;
}
