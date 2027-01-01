// A small network, built step by step and run on the processor (src/net.rs, which checks every shape before it comes
// here): what reads text in pictures. Flat arguments only. ggml keeps the graph, its memory and its threads. The steps a
// picture's network spends its time in are written here: ggml's own want each channel apart, and turn the picture round
// before and after.
#include "ggml-alloc.h"
#include "ggml-backend.h"
#include "ggml-cpu.h"
#include "ggml.h"
#include "shim_log.h"
#include <algorithm>
#include <deque>
#include <new>
#include <vector>

#if defined(__aarch64__) || defined(_M_ARM64)
#include <arm_neon.h>
typedef float32x4_t Few;
static const int FEW = 4;
static inline Few of(const float * p) { return vld1q_f32(p); }
static inline Few all(float f) { return vdupq_n_f32(f); }
static inline void put(float * p, Few a) { vst1q_f32(p, a); }
static inline Few plus(Few a, Few b) { return vaddq_f32(a, b); }
static inline Few times(Few a, Few b) { return vmulq_f32(a, b); }
static inline Few times_plus(Few a, Few b, Few c) { return vfmaq_f32(c, a, b); }
static inline Few most(Few a, Few b) { return vmaxq_f32(a, b); }
static inline Few over(Few a, Few b) { return vdivq_f32(a, b); }
static inline Few size_of(Few a) { return vabsq_f32(a); }
#else
#include <immintrin.h>
typedef __m256 Few;
static const int FEW = 8;
static inline Few of(const float * p) { return _mm256_loadu_ps(p); }
static inline Few all(float f) { return _mm256_set1_ps(f); }
static inline void put(float * p, Few a) { _mm256_storeu_ps(p, a); }
static inline Few plus(Few a, Few b) { return _mm256_add_ps(a, b); }
static inline Few times(Few a, Few b) { return _mm256_mul_ps(a, b); }
static inline Few times_plus(Few a, Few b, Few c) { return _mm256_fmadd_ps(a, b, c); }
static inline Few most(Few a, Few b) { return _mm256_max_ps(a, b); }
static inline Few over(Few a, Few b) { return _mm256_div_ps(a, b); }
static inline Few size_of(Few a) { return _mm256_andnot_ps(_mm256_set1_ps(-0.0f), a); }
#endif

// The steps, as `Op` in src/net.rs numbers them. `i` and `f` are the numbers each one takes
enum {
    ADD, SUB, MUL, DIV, MATMUL, RELU, SIGMOID, GELU, SQR, SQRT, SOFTMAX, MEAN,
    SCALE,   // f: times, plus
    CLAMP,   // f: least, most
    PERMUTE, // i: where each dimension goes
    RESHAPE, // i: the four sizes
    SLICE,   // i: dimension, from, how many
    CONCAT,  // i: dimension
    REPEAT,  // i: the four sizes
    CONV,    // i: as `Window`. b: the weights, as `packed` in src/net.rs lays them
    EACH,    // the same, each channel by itself
    MOST, AVERAGE, // i: as `Window`
};

// How a step looks at a picture, whose channels lie together: what it gives, what it looks at, its step, the edge before,
// how far apart, and what is done to each number after
struct Window {
    int64_t channels, wide, high, size_x, size_y, step_x, step_y, edge_x, edge_y, apart_x, apart_y, then;
};

static const size_t STEPS = 8192;
// channels written at once, and points
static const int WIDE = 16;
static const int POINTS = 6;
static const int PARTS = WIDE / FEW;

struct ce_any {
    ggml_backend_t backend = nullptr;
    ggml_gallocr_t alloc = nullptr;
    // its threads, kept between two runs
    ggml_threadpool * pool = nullptr;
    // the graph of the newest picture, and its windows
    ggml_context * graph = nullptr;
    std::deque<Window> windows;
    // the weights, each with its memory
    std::vector<ggml_context *> held;
    std::vector<ggml_backend_buffer_t> memory;
};

// x * (1 + erf(x / sqrt 2)) / 2, erf as Abramowitz and Stegun's 7.1.28, which is right to 3e-7
static inline Few gelu(Few x) {
    const Few z = times(size_of(x), all(0.70710678f));
    Few p = all(0.0000430638f);
    for (float f : {0.0002765672f, 0.0001520143f, 0.0092705272f, 0.0422820123f, 0.0705230784f, 1.0f}) p = times_plus(p, z, all(f));
    for (int k = 0; k < 4; k++) p = times(p, p);
    // for x below 0 erf(-x) = -erf(x): half of |x| * erf + x either way
    const Few e = plus(all(1.0f), over(all(-1.0f), p));
    return times(all(0.5f), times_plus(size_of(x), e, x));
}

static inline Few then(Few x, int64_t what) {
    return what == 1 ? most(x, all(0.0f)) : what == 2 ? gelu(x) : x;
}

// `many` points next to each other, WIDE channels of them: `w` has for each place looked at and each channel there WIDE weights
template <int many>
static void square(const float * const * from, int64_t places, int64_t channels, const float * w, const float * bias, int64_t what, float * out) {
    Few sum[many][PARTS];
    for (int r = 0; r < many; r++) for (int v = 0; v < PARTS; v++) sum[r][v] = of(bias + v * FEW);
    for (int64_t k = 0; k < places; k++, from += POINTS) {
        for (int64_t c = 0; c < channels; c++, w += WIDE) {
            Few by[PARTS];
            for (int v = 0; v < PARTS; v++) by[v] = of(w + v * FEW);
            for (int r = 0; r < many; r++) {
                const Few x = all(from[r][c]);
                for (int v = 0; v < PARTS; v++) sum[r][v] = times_plus(x, by[v], sum[r][v]);
            }
        }
    }
    for (int r = 0; r < many; r++) for (int v = 0; v < PARTS; v++) put(out + r * WIDE + v * FEW, then(sum[r][v], what));
}

static void (* const SQUARES[POINTS])(const float * const *, int64_t, int64_t, const float *, const float *, int64_t, float *) = {
    square<1>, square<2>, square<3>, square<4>, square<5>, square<6>,
};

// This thread's share of a picture's points, POINTS at a time: `f(which picture, x, y, how many)`
template <class F>
static void shared_out(const Window & w, int64_t pictures, int ith, int nth, F f) {
    const int64_t runs = (w.wide + POINTS - 1) / POINTS, all = runs * w.high * pictures;
    for (int64_t t = all * ith / nth; t < all * (ith + 1) / nth; t++) {
        const int64_t x = t % runs * POINTS, y = t / runs % w.high;
        f(t / runs / w.high, x, y, (int) std::min<int64_t>(POINTS, w.wide - x));
    }
}

// Where the places looked at from point (x, y) are; null outside of the picture
static inline const float * place(const Window & w, const ggml_tensor * a, const float * picture, int64_t x, int64_t y, int64_t kx, int64_t ky) {
    const int64_t sx = x * w.step_x - w.edge_x + kx * w.apart_x, sy = y * w.step_y - w.edge_y + ky * w.apart_y;
    return sx < 0 || sy < 0 || sx >= a->ne[1] || sy >= a->ne[2] ? nullptr : picture + (sy * a->ne[1] + sx) * a->ne[0];
}

static void conv(ggml_tensor * dst, int ith, int nth, void * window) {
    const Window & w = *(const Window *) window;
    const ggml_tensor * a = dst->src[0];
    const int64_t in = a->ne[0], out = w.channels, blocks = (out + WIDE - 1) / WIDE, places = w.size_x * w.size_y;
    const float * bias = (const float *) dst->src[1]->data, * weights = bias + blocks * WIDE;
    const std::vector<float> nothing(in);
    std::vector<const float *> from(places * POINTS);
    float some[POINTS * WIDE];
    shared_out(w, a->ne[3], ith, nth, [&](int64_t n, int64_t x, int64_t y, int many) {
        const float * picture = (const float *) a->data + n * in * a->ne[1] * a->ne[2];
        float * to = (float *) dst->data + ((n * w.high + y) * w.wide + x) * out;
        for (int64_t k = 0; k < places; k++) for (int r = 0; r < many; r++) {
            const float * p = place(w, a, picture, x + r, y, k % w.size_x, k / w.size_x);
            from[k * POINTS + r] = p ? p : nothing.data();
        }
        for (int64_t b = 0; b < blocks; b++) {
            SQUARES[many - 1](from.data(), places, in, weights + b * places * in * WIDE, bias + b * WIDE, w.then, some);
            const int64_t left = std::min<int64_t>(WIDE, out - b * WIDE);
            for (int r = 0; r < many; r++) std::copy_n(some + r * WIDE, left, to + r * out + b * WIDE);
        }
    });
}

// The places looked at from point (x, y) that are in the picture, each with its number
typedef std::vector<std::pair<const float *, int64_t>> There;
static void gather(const Window & w, const ggml_tensor * a, const float * picture, int64_t x, int64_t y, There & there) {
    there.clear();
    for (int64_t ky = 0; ky < w.size_y; ky++) for (int64_t kx = 0; kx < w.size_x; kx++) {
        if (const float * p = place(w, a, picture, x, y, kx, ky)) there.emplace_back(p, ky * w.size_x + kx);
    }
}

static void each(ggml_tensor * dst, int ith, int nth, void * window) {
    const Window & w = *(const Window *) window;
    const ggml_tensor * a = dst->src[0];
    const int64_t c = a->ne[0];
    const float * bias = (const float *) dst->src[1]->data, * weights = bias + c;
    There there;
    shared_out(w, a->ne[3], ith, nth, [&](int64_t n, int64_t x0, int64_t y, int many) {
        const float * picture = (const float *) a->data + n * c * a->ne[1] * a->ne[2];
        for (int r = 0; r < many; r++) {
            gather(w, a, picture, x0 + r, y, there);
            float * to = (float *) dst->data + ((n * w.high + y) * w.wide + x0 + r) * c;
            int64_t k = 0;
            for (; k + WIDE <= c; k += WIDE) {
                Few sum[PARTS];
                for (int v = 0; v < PARTS; v++) sum[v] = of(bias + k + v * FEW);
                for (auto & p : there) for (int v = 0; v < PARTS; v++) sum[v] = times_plus(of(p.first + k + v * FEW), of(weights + p.second * c + k + v * FEW), sum[v]);
                for (int v = 0; v < PARTS; v++) put(to + k + v * FEW, then(sum[v], w.then));
            }
            for (; k < c; k++) {
                float sum = bias[k], some[FEW];
                for (auto & p : there) sum += p.first[k] * weights[p.second * c + k];
                put(some, then(all(sum), w.then));
                to[k] = some[0];
            }
        }
    });
}

template <bool largest>
static void pool(ggml_tensor * dst, int ith, int nth, void * window) {
    const Window & w = *(const Window *) window;
    const ggml_tensor * a = dst->src[0];
    const int64_t c = a->ne[0];
    There there;
    shared_out(w, a->ne[3], ith, nth, [&](int64_t n, int64_t x0, int64_t y, int many) {
        const float * picture = (const float *) a->data + n * c * a->ne[1] * a->ne[2];
        for (int r = 0; r < many; r++) {
            gather(w, a, picture, x0 + r, y, there);
            float * to = (float *) dst->data + ((n * w.high + y) * w.wide + x0 + r) * c;
            std::copy_n(there[0].first, c, to);
            for (size_t p = 1; p < there.size(); p++) {
                const float * q = there[p].first;
                for (int64_t k = 0; k < c; k++) to[k] = largest ? std::max(to[k], q[k]) : to[k] + q[k];
            }
            if (!largest) for (int64_t k = 0; k < c; k++) to[k] /= (float) there.size();
        }
    });
}

static void gelus(ggml_tensor * dst, int ith, int nth, void *) {
    const int64_t n = ggml_nelements(dst), from = n * ith / nth, to = n * (ith + 1) / nth;
    const float * a = (const float *) dst->src[0]->data;
    float * d = (float *) dst->data;
    int64_t k = from;
    for (; k + FEW <= to; k += FEW) put(d + k, gelu(of(a + k)));
    for (; k < to; k++) {
        float some[FEW];
        put(some, gelu(all(a[k])));
        d[k] = some[0];
    }
}

extern "C" {

void ce_any_close(ce_any * n) {
    if (!n) return;
    if (n->graph) ggml_free(n->graph);
    if (n->alloc) ggml_gallocr_free(n->alloc);
    for (auto b : n->memory) ggml_backend_buffer_free(b);
    for (auto c : n->held) ggml_free(c);
    if (n->backend) ggml_backend_free(n->backend);
    if (n->pool) ggml_threadpool_free(n->pool);
    delete n;
}

// `hurry` not 0 ends a run that is under way
ce_any * ce_any_open(int threads, const int * hurry) {
    ce_quiet();
    ce_any * n = new (std::nothrow) ce_any;
    if (!n) return nullptr;
    n->backend = ggml_backend_cpu_init();
    if (n->backend) n->alloc = ggml_gallocr_new(ggml_backend_get_default_buffer_type(n->backend));
    ggml_threadpool_params p = ggml_threadpool_params_default(threads);
    // between two runs they sleep at once
    p.poll = 0;
    if (n->alloc) n->pool = ggml_threadpool_new(&p);
    if (!n->pool) {
        ce_any_close(n);
        return nullptr;
    }
    ggml_backend_cpu_set_n_threads(n->backend, threads);
    ggml_backend_cpu_set_threadpool(n->backend, n->pool);
    ggml_backend_cpu_set_abort_callback(n->backend, [](void * h) { return *(const volatile int *) h != 0; }, const_cast<int *>(hurry));
    return n;
}

// A weight, copied; it stays until the net is closed
ggml_tensor * ce_any_weight(ce_any * n, const int64_t * ne, const float * data) {
    ggml_init_params p = {ggml_tensor_overhead(), nullptr, true};
    ggml_context * c = ggml_init(p);
    if (!c) return nullptr;
    n->held.push_back(c);
    ggml_tensor * t = ggml_new_tensor(c, GGML_TYPE_F32, 4, ne);
    ggml_backend_buffer_t b = ggml_backend_alloc_ctx_tensors(c, n->backend);
    if (!b) return nullptr;
    n->memory.push_back(b);
    ggml_backend_tensor_set(t, data, 0, ggml_nbytes(t));
    return t;
}

// A new graph: every step of the one before is gone. Its input
ggml_tensor * ce_any_begin(ce_any * n, const int64_t * ne) {
    if (n->graph) ggml_free(n->graph);
    n->windows.clear();
    ggml_init_params p = {STEPS * ggml_tensor_overhead() + ggml_graph_overhead_custom(STEPS, false), nullptr, true};
    n->graph = ggml_init(p);
    if (!n->graph) return nullptr;
    ggml_tensor * t = ggml_new_tensor(n->graph, GGML_TYPE_F32, 4, ne);
    ggml_set_input(t);
    return t;
}

ggml_tensor * ce_any_op(ce_any * n, int op, ggml_tensor * a, ggml_tensor * b, const int64_t * i, const float * f) {
    ggml_context * c = n->graph;
    // a step may be three of ggml's
    if (ggml_used_mem(c) + 4 * ggml_tensor_overhead() + ggml_graph_overhead_custom(STEPS, false) > ggml_get_mem_size(c)) return nullptr;
    switch (op) {
        case ADD: return ggml_add(c, a, b);
        case SUB: return ggml_sub(c, a, b);
        case MUL: return ggml_mul(c, a, b);
        case DIV: return ggml_div(c, a, b);
        case MATMUL: return ggml_mul_mat(c, a, b);
        case RELU: return ggml_relu(c, a);
        case SIGMOID: return ggml_sigmoid(c, a);
        case SQR: return ggml_sqr(c, a);
        case SQRT: return ggml_sqrt(c, a);
        case SOFTMAX: return ggml_soft_max(c, a);
        case MEAN: return ggml_mean(c, a);
        case SCALE: return ggml_scale_bias(c, a, f[0], f[1]);
        case CLAMP: return ggml_clamp(c, a, f[0], f[1]);
        case PERMUTE: return ggml_cont(c, ggml_permute(c, a, (int) i[0], (int) i[1], (int) i[2], (int) i[3]));
        case RESHAPE: return ggml_reshape_4d(c, a, i[0], i[1], i[2], i[3]);
        case SLICE: {
            int64_t ne[4] = {a->ne[0], a->ne[1], a->ne[2], a->ne[3]};
            ne[i[0]] = i[2];
            return ggml_cont(c, ggml_view_4d(c, a, ne[0], ne[1], ne[2], ne[3], a->nb[1], a->nb[2], a->nb[3], (size_t) i[1] * a->nb[i[0]]));
        }
        case CONCAT: return ggml_concat(c, a, b, (int) i[0]);
        case REPEAT: return ggml_repeat_4d(c, a, i[0], i[1], i[2], i[3]);
        case GELU: return ggml_custom_4d(c, GGML_TYPE_F32, a->ne[0], a->ne[1], a->ne[2], a->ne[3], &a, 1, gelus, GGML_N_TASKS_MAX, nullptr);
        case CONV: case EACH: case MOST: case AVERAGE: {
            n->windows.push_back({i[0], i[1], i[2], i[3], i[4], i[5], i[6], i[7], i[8], i[9], i[10], i[11]});
            ggml_tensor * of[2] = {a, b};
            return ggml_custom_4d(c, GGML_TYPE_F32, i[0], i[1], i[2], a->ne[3], of, b ? 2 : 1, op == CONV ? conv : op == EACH ? each : op == MOST ? pool<true> : pool<false>, GGML_N_TASKS_MAX, &n->windows.back());
        }
        default: return nullptr;
    }
}

// Runs the graph that gives `out`. 0, 1 when `hurry` ended it, -1 when it failed
int ce_any_run(ce_any * n, ggml_tensor * in, const float * from, ggml_tensor * out, float * to) {
    ggml_set_output(out);
    ggml_cgraph * g = ggml_new_graph_custom(n->graph, STEPS, false);
    ggml_build_forward_expand(g, out);
    if (!ggml_gallocr_alloc_graph(n->alloc, g)) return -1;
    ggml_backend_tensor_set(in, from, 0, ggml_nbytes(in));
    const ggml_status s = ggml_backend_graph_compute(n->backend, g);
    if (s == GGML_STATUS_ABORTED) return 1;
    if (s != GGML_STATUS_SUCCESS) return -1;
    ggml_backend_tensor_get(out, to, 0, ggml_nbytes(out));
    return 0;
}

}
