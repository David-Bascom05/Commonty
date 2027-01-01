// Commonty's thin C layer for a plain network of pictures (src/net.rs): its steps are given one at a time, each already
// checked by the Rust side for what it takes and makes, put together as one ggml graph, and run on the processor.
#include "shim_log.h"
#include "ggml.h"
#include "ggml-alloc.h"
#include "ggml-backend.h"
#include "ggml-cpu.h"
#include <algorithm>
#include <cstdint>
#include <cstring>
#include <deque>
#include <new>
#include <vector>
#if defined(__AVX2__) && defined(__FMA__)
#include <immintrin.h>
#elif defined(__ARM_NEON) && defined(__aarch64__)
#include <arm_neon.h>
#endif

namespace {

// how a kernel goes over a picture
struct Way { int across, down, left, top, apart_x, apart_y; };
// what `clip` and `depth` are told
struct Ends { float least, most; int by, last; };

struct Net {
    // its threads, kept between two runs
    ggml_threadpool * pool = nullptr;
    ggml_context * weights = nullptr, * steps = nullptr;
    ggml_backend_t cpu = nullptr;
    ggml_backend_buffer_t held = nullptr;
    ggml_gallocr_t room = nullptr;
    ggml_cgraph * graph = nullptr;
    std::vector<ggml_tensor *> made, out;
    // the weights in the order they came in, for a picture of any size; and how many of them this one has asked for
    std::vector<ggml_tensor *> kept;
    size_t asked = 0;
    struct Given { ggml_tensor * to; const float * from, * by; int64_t parts; };
    std::vector<Given> given;
    // each stays where it is: a step holds its address
    std::deque<Way> ways;
    std::deque<Ends> ends;
    ggml_tensor * in = nullptr;
    ~Net() {
        if (room) ggml_gallocr_free(room);
        if (held) ggml_backend_buffer_free(held);
        if (cpu) ggml_backend_free(cpu);
        if (steps) ggml_free(steps);
        if (weights) ggml_free(weights);
        if (pool) ggml_threadpool_free(pool);
    }
};

// each thread its rows: [width, height, channels, pictures], one number a channel in b (and c)
template <typename F> void each_row(ggml_tensor * to, int ith, int nth, F f) {
    const int64_t rows = to->ne[1] * to->ne[2] * to->ne[3];
    const int64_t first = rows * ith / nth, end = rows * (ith + 1) / nth;
    const float * x = (const float *) to->src[0]->data;
    for (int64_t r = first; r < end; ++r) {
        const int64_t channel = (r / to->ne[1]) % to->ne[2];
        f((float *) to->data + r * to->ne[0], x + r * to->ne[0], channel, to->ne[0]);
    }
}

// where it is below nought, times the channel's slope
void prelu(ggml_tensor * to, int ith, int nth, void *) {
    const float * slope = (const float *) to->src[1]->data;
    const bool one = ggml_nelements(to->src[1]) == 1;
    each_row(to, ith, nth, [&](float * y, const float * x, int64_t c, int64_t n) {
        const float s = slope[one ? 0 : c];
        for (int64_t i = 0; i < n; ++i) y[i] = std::max(x[i], 0.0f) + s * std::min(x[i], 0.0f);
    });
}

// times one number a channel, and another added
void scale(ggml_tensor * to, int ith, int nth, void *) {
    const bool one = to->src[1]->ne[0] == 1; // for every channel the same
    const float * by = (const float *) to->src[1]->data, * more = (const float *) to->src[2]->data;
    each_row(to, ith, nth, [&](float * y, const float * x, int64_t c, int64_t n) {
        const float m = by[one ? 0 : c], a = more[one ? 0 : c];
        for (int64_t i = 0; i < n; ++i) y[i] = x[i] * m + a;
    });
}

// held between two numbers, the bits of two floats (ggml's own writes over what it was given)
void clip(ggml_tensor * to, int ith, int nth, void * held) {
    const Ends & e = *(const Ends *) held;
    each_row(to, ith, nth, [&](float * y, const float * x, int64_t, int64_t n) {
        for (int64_t i = 0; i < n; ++i) y[i] = std::min(std::max(x[i], e.least), e.most);
    });
}

// squares of `by` by `by` places from as many channels: a square's channels beside each other (`last`), or each apart
void depth(ggml_tensor * to, int ith, int nth, void * held) {
    const Ends & e = *(const Ends *) held;
    const ggml_tensor * in = to->src[0];
    const int64_t w = in->ne[0], h = in->ne[1], out = to->ne[2], by = e.by, rows = to->ne[1] * out;
    for (int64_t r = rows * ith / nth; r < rows * (ith + 1) / nth; ++r) {
        const int64_t y = r % to->ne[1], c = r / to->ne[1];
        float * line = (float *) to->data + r * to->ne[0];
        for (int64_t j = 0; j < by; ++j) {
            const int64_t at = (y % by) * by + j, from = e.last ? c * by * by + at : at * out + c;
            const float * x = (const float *) in->data + (from * h + y / by) * w;
            for (int64_t i = 0; i < w; ++i) line[i * by + j] = x[i];
        }
    }
}

// one after the other in memory, copied only when it is not already
ggml_tensor * flat(ggml_context * c, ggml_tensor * t) { return ggml_is_contiguous(t) ? t : ggml_cont(c, t); }

// ggml's own convolution lays the whole picture out anew for each kernel, which for the small networks here costs more than
// the sums. This one takes sixteen places at a time: what the kernel sees of them is packed, and four kernels go over it at once.
const int WIDE = 16, MANY = 6, TAPS = 256;

// sums[kernel][place] += kernel[kernel][tap] * seen[tap][place]
#if defined(__AVX2__) && defined(__FMA__)
void sums(const float * const * k, const float * seen, int taps, float * to) {
    __m256 s[MANY][2];
    for (int o = 0; o < MANY; ++o) { s[o][0] = _mm256_loadu_ps(to + o * WIDE); s[o][1] = _mm256_loadu_ps(to + o * WIDE + 8); }
    for (int t = 0; t < taps; ++t) {
        const __m256 a = _mm256_loadu_ps(seen + t * WIDE), b = _mm256_loadu_ps(seen + t * WIDE + 8);
        for (int o = 0; o < MANY; ++o) {
            const __m256 v = _mm256_broadcast_ss(k[o] + t);
            s[o][0] = _mm256_fmadd_ps(v, a, s[o][0]);
            s[o][1] = _mm256_fmadd_ps(v, b, s[o][1]);
        }
    }
    for (int o = 0; o < MANY; ++o) { _mm256_storeu_ps(to + o * WIDE, s[o][0]); _mm256_storeu_ps(to + o * WIDE + 8, s[o][1]); }
}
// one kernel alone, over WIDE places of a row: seen[tap] is where its tap begins
void alone(const float * k, const float * const * seen, int64_t at, int taps, float * to) {
    __m256 a = _mm256_loadu_ps(to), b = _mm256_loadu_ps(to + 8);
    for (int t = 0; t < taps; ++t) {
        const __m256 v = _mm256_broadcast_ss(k + t);
        a = _mm256_fmadd_ps(v, _mm256_loadu_ps(seen[t] + at), a);
        b = _mm256_fmadd_ps(v, _mm256_loadu_ps(seen[t] + at + 8), b);
    }
    _mm256_storeu_ps(to, a); _mm256_storeu_ps(to + 8, b);
}
#elif defined(__ARM_NEON) && defined(__aarch64__)
void sums(const float * const * k, const float * seen, int taps, float * to) {
    float32x4_t s[MANY][4];
    for (int o = 0; o < MANY; ++o) for (int i = 0; i < 4; ++i) s[o][i] = vld1q_f32(to + o * WIDE + i * 4);
    for (int t = 0; t < taps; ++t) {
        const float32x4x4_t x = vld1q_f32_x4(seen + t * WIDE);
        for (int o = 0; o < MANY; ++o) for (int i = 0; i < 4; ++i) s[o][i] = vfmaq_n_f32(s[o][i], x.val[i], k[o][t]);
    }
    for (int o = 0; o < MANY; ++o) for (int i = 0; i < 4; ++i) vst1q_f32(to + o * WIDE + i * 4, s[o][i]);
}
void alone(const float * k, const float * const * seen, int64_t at, int taps, float * to) {
    float32x4x4_t s = vld1q_f32_x4(to);
    for (int t = 0; t < taps; ++t) {
        const float32x4x4_t x = vld1q_f32_x4(seen[t] + at);
        for (int i = 0; i < 4; ++i) s.val[i] = vfmaq_n_f32(s.val[i], x.val[i], k[t]);
    }
    vst1q_f32_x4(to, s);
}
#else
void sums(const float * const * k, const float * seen, int taps, float * to) {
    for (int t = 0; t < taps; ++t) for (int o = 0; o < MANY; ++o) for (int i = 0; i < WIDE; ++i) to[o * WIDE + i] += k[o][t] * seen[t * WIDE + i];
}
void alone(const float * k, const float * const * seen, int64_t at, int taps, float * to) {
    for (int t = 0; t < taps; ++t) for (int i = 0; i < WIDE; ++i) to[i] += k[t] * seen[t][at + i];
}
#endif

// what a row of the picture, with nought beyond its ends, has at the n places from x on
inline void row(const float * from, int64_t width, int64_t x, int step, int n, float * to) {
    if (!from) { std::memset(to, 0, n * sizeof(float)); return; }
    if (step == 1) {
        const int before = (int) std::clamp<int64_t>(-x, 0, n), inside = (int) std::clamp<int64_t>(width - x, before, n);
        std::fill(to, to + before, 0.0f);
        if (inside > before) std::memcpy(to + before, from + x + before, (inside - before) * sizeof(float));
        std::fill(to + inside, to + n, 0.0f);
        return;
    }
    for (int i = 0; i < n; ++i, x += step) to[i] = x >= 0 && x < width ? from[x] : 0.0f;
}

// src: the picture, the kernel, a number to add for each kernel
void conv(ggml_tensor * to, int ith, int nth, void * held) {
    const Way & w = *(const Way *) held;
    const ggml_tensor * in = to->src[0], * ke = to->src[1];
    const int64_t W = in->ne[0], H = in->ne[1], C = in->ne[2], KW = ke->ne[0], KH = ke->ne[1], OW = to->ne[0], OH = to->ne[1], O = to->ne[2];
    const float * x = (const float *) in->data, * k = (const float *) ke->data, * more = (const float *) to->src[2]->data;
    float * y = (float *) to->data;
    const int64_t taps = C * KH * KW, places = OW * OH, tiles = (places + WIDE - 1) / WIDE;
    std::vector<float> seen((size_t) TAPS * WIDE), acc((size_t) ((O + MANY - 1) / MANY * MANY) * WIDE);
    const std::vector<float> none(TAPS, 0.0f);
    for (int64_t tile = tiles * ith / nth; tile < tiles * (ith + 1) / nth; ++tile) {
        const int64_t first = tile * WIDE;
        const int n = (int) std::min<int64_t>(WIDE, places - first);
        std::fill(acc.begin(), acc.end(), 0.0f);
        // the places may run over the ends of rows
        struct { int at, run; int64_t x, y; } parts[WIDE];
        int many = 0;
        for (int i = 0; i < n; i += parts[many++].run) {
            const int64_t ox = (first + i) % OW, oy = (first + i) / OW;
            parts[many] = {i, (int) std::min<int64_t>(n - i, OW - ox), ox * w.across - w.left, oy * w.down - w.top};
        }
        int64_t c = 0, ky = 0, kx = 0;
        for (int64_t t0 = 0; t0 < taps; t0 += TAPS) {
            const int now = (int) std::min<int64_t>(TAPS, taps - t0);
            for (int t = 0; t < now; ++t) {
                float * s = seen.data() + t * WIDE;
                for (int i = 0; i < many; ++i) {
                    const int64_t yy = parts[i].y + ky * w.apart_y, xx = parts[i].x + kx * w.apart_x;
                    const float * from = yy >= 0 && yy < H ? x + (c * H + yy) * W : nullptr;
                    if (from && parts[i].run == WIDE && w.across == 1 && xx >= 0 && xx + WIDE <= W) std::memcpy(s, from + xx, WIDE * sizeof(float));
                    else row(from, W, xx, w.across, parts[i].run, s + parts[i].at);
                }
                for (int i = n; i < WIDE; ++i) s[i] = 0.0f;
                if (++kx == KW) { kx = 0; if (++ky == KH) { ky = 0; ++c; } }
            }
            for (int64_t o = 0; o < O; o += MANY) {
                const float * ks[MANY];
                for (int j = 0; j < MANY; ++j) ks[j] = o + j < O ? k + (o + j) * taps + t0 : none.data();
                sums(ks, seen.data(), now, acc.data() + o * WIDE);
            }
        }
        for (int64_t o = 0; o < O; ++o) for (int i = 0; i < n; ++i) y[o * places + first + i] = acc[o * WIDE + i] + more[o];
    }
}

// the same where each channel has a kernel of its own
void each(ggml_tensor * to, int ith, int nth, void * held) {
    const Way & w = *(const Way *) held;
    const ggml_tensor * in = to->src[0], * ke = to->src[1];
    const int64_t W = in->ne[0], H = in->ne[1], KW = ke->ne[0], KH = ke->ne[1], OW = to->ne[0], OH = to->ne[1];
    const float * more = (const float *) to->src[2]->data;
    // for each row of the kernel the picture's row it goes over, with its edges: one that steps by one place has all its taps
    // in that row, and any other a row of its own for each
    const bool close = w.across == 1;
    const int64_t reach = (KW - 1) * w.apart_x, span = OW + (close ? reach : 0) + WIDE;
    std::vector<float> held_rows((size_t) (KH * (close ? 1 : KW) * span), 0.0f);
    std::vector<const float *> seen(KH * KW);
    const int64_t rows = OH * to->ne[2];
    for (int64_t r = rows * ith / nth; r < rows * (ith + 1) / nth; ++r) {
        const int64_t c = r / OH, oy = r % OH;
        const float * x = (const float *) in->data + c * H * W, * k = (const float *) ke->data + c * KH * KW;
        float * y = (float *) to->data + r * OW;
        for (int64_t ky = 0; ky < KH; ++ky) {
            const int64_t yy = oy * w.down - w.top + ky * w.apart_y;
            const float * from = yy >= 0 && yy < H ? x + yy * W : nullptr;
            if (close) row(from, W, -w.left, 1, (int) (OW + reach), held_rows.data() + ky * span);
            for (int64_t kx = 0; kx < KW; ++kx) {
                float * one = held_rows.data() + (close ? ky * span + kx * w.apart_x : (ky * KW + kx) * span);
                if (!close) row(from, W, kx * w.apart_x - w.left, w.across, (int) OW, one);
                seen[ky * KW + kx] = one;
            }
        }
        for (int64_t i = 0; i < OW; i += WIDE) {
            float some[WIDE];
            std::fill(some, some + WIDE, more[c]);
            alone(k, seen.data(), i, (int) (KH * KW), some);
            std::copy(some, some + std::min<int64_t>(WIDE, OW - i), y + i);
        }
    }
}

// the largest of what a kernel sees, or the middle of it: what is beyond the picture's ends is not counted
template <bool middle> void pool(ggml_tensor * to, int ith, int nth, void * held) {
    const Way & w = *(const Way *) held;
    const ggml_tensor * in = to->src[0];
    const int64_t W = in->ne[0], H = in->ne[1], OW = to->ne[0], OH = to->ne[1], KW = w.apart_x, KH = w.apart_y;
    const int64_t rows = OH * to->ne[2] * to->ne[3];
    for (int64_t r = rows * ith / nth; r < rows * (ith + 1) / nth; ++r) {
        const int64_t oy = r % OH, y0 = std::max<int64_t>(0, oy * w.down - w.top), y1 = std::min<int64_t>(H, oy * w.down - w.top + KH);
        const float * x = (const float *) in->data + r / OH * H * W;
        float * y = (float *) to->data + r * OW;
        for (int64_t ox = 0; ox < OW; ++ox) {
            const int64_t x0 = std::max<int64_t>(0, ox * w.across - w.left), x1 = std::min<int64_t>(W, ox * w.across - w.left + KW);
            float v = middle ? 0.0f : x[y0 * W + x0];
            for (int64_t j = y0; j < y1; ++j) for (int64_t i = x0; i < x1; ++i) v = middle ? v + x[j * W + i] : std::max(v, x[j * W + i]);
            y[ox] = middle ? v / (float) ((y1 - y0) * (x1 - x0)) : v;
        }
    }
}

// x * (1 + erf(x / sqrt 2)) / 2, erf as Abramowitz and Stegun's 7.1.28, which is right to 3e-7: a plain sum, which the
// compiler does eight at a time
void gelu(ggml_tensor * to, int ith, int nth, void *) {
    each_row(to, ith, nth, [&](float * y, const float * x, int64_t, int64_t n) {
        for (int64_t i = 0; i < n; ++i) {
            const float a = x[i] < 0 ? -x[i] : x[i], z = a * 0.70710678f;
            float p = 1.0f + z * (0.0705230784f + z * (0.0422820123f + z * (0.0092705272f + z * (0.0001520143f + z * (0.0002765672f + z * 0.0000430638f)))));
            p *= p; p *= p; p *= p; p *= p;
            // for x below nought erf(-x) = -erf(x): half of |x| * erf + x either way
            y[i] = 0.5f * (a * (1.0f - 1.0f / p) + x[i]);
        }
    });
}

ggml_tensor * own(ggml_context * c, ggml_custom_op_t f, std::vector<ggml_tensor *> a) {
    const int64_t * n = a[0]->ne;
    a[0] = flat(c, a[0]);
    return ggml_custom_4d(c, GGML_TYPE_F32, n[0], n[1], n[2], n[3], a.data(), (int) a.size(), f, GGML_N_TASKS_MAX, nullptr);
}

} // namespace

extern "C" {

// the words of net.rs' `Op`
enum { CONV, EACH, PRELU, SCALE, ADD, MUL, RELU, SIGMOID, POOL, NEAREST, PAD, NORM, CONCAT, SHAPE, TURN, FULL, SOFTMAX, SMOOTH, CLIP, DEPTH, SUM, LESS, OVER, SQUARE, ROOT, GELU, PART, MIDDLE };

// `stop` ends a run that is under way, once it is set
Net * ce_net_open(int threads, const void * stop) {
    ce_quiet();
    Net * n = new (std::nothrow) Net;
    if (!n) return nullptr;
    ggml_threadpool_params p = ggml_threadpool_params_default(threads);
    // between two runs they sleep at once
    p.poll = 0;
    n->cpu = ggml_backend_cpu_init();
    n->pool = ggml_threadpool_new(&p);
    if (n->cpu) n->room = ggml_gallocr_new(ggml_backend_get_default_buffer_type(n->cpu));
    if (!n->room || !n->pool) { delete n; return nullptr; }
    ggml_backend_cpu_set_n_threads(n->cpu, threads);
    ggml_backend_cpu_set_threadpool(n->cpu, n->pool);
    ggml_backend_cpu_set_abort_callback(n->cpu, [](void * s) { return *(const volatile bool *) s; }, const_cast<void *>(stop));
    return n;
}

void ce_net_close(Net * n) { delete n; }

// for a picture of the first size, or of another: every step is gone, and the weights stay
int ce_net_begin(Net * n, int things) {
    const size_t many = (size_t) things * 8 + 64, room = ggml_tensor_overhead() * many + ggml_graph_overhead_custom(many, false);
    if (!n->weights) n->weights = ggml_init({room, nullptr, true});
    if (n->steps) ggml_free(n->steps);
    n->steps = ggml_init({room, nullptr, true});
    n->graph = nullptr;
    n->in = nullptr;
    n->asked = 0;
    n->made.clear(); n->out.clear(); n->ways.clear(); n->ends.clear();
    if (!n->weights || !n->steps) return 1;
    n->graph = ggml_new_graph_custom(n->steps, many, false);
    return 0;
}

// `data` stays the caller's, until ce_net_ready; none for one that is here from before, which is to be of the same shape.
// `by`: each of as many equal parts of them times one number, or none. The caller's too
int ce_net_weight(Net * n, const float * data, const int64_t * ne, const float * by, int64_t parts) {
    if (!data) {
        if (n->asked >= n->kept.size() || !std::equal(ne, ne + 4, n->kept[n->asked]->ne)) return -1;
        n->made.push_back(n->kept[n->asked++]);
        return (int) n->made.size() - 1;
    }
    ggml_tensor * t = ggml_new_tensor_4d(n->weights, GGML_TYPE_F32, ne[0], ne[1], ne[2], ne[3]);
    n->given.push_back({t, data, by, parts});
    n->kept.push_back(t);
    n->made.push_back(t);
    return (int) n->made.size() - 1;
}

int ce_net_input(Net * n, const int64_t * ne) {
    n->in = ggml_new_tensor_4d(n->steps, GGML_TYPE_F32, ne[0], ne[1], ne[2], ne[3]);
    ggml_set_input(n->in);
    n->made.push_back(n->in);
    return (int) n->made.size() - 1;
}

// one step: what it is, what it takes, its eight numbers. Its place among what is made, or below nought
int ce_net_step(Net * n, int op, const int * from, int count, const int64_t * p) {
    ggml_context * c = n->steps;
    std::vector<ggml_tensor *> a;
    for (int i = 0; i < count; ++i) {
        if (from[i] < 0 || from[i] >= (int) n->made.size()) return -1;
        a.push_back(n->made[from[i]]);
    }
    ggml_tensor * t = nullptr;
    switch (op) {
        // a = the picture, its kernel, what is added; p = stride and padding across and down, dilation, and the size of what is made
        case CONV:
        case EACH:
            n->ways.push_back({(int) p[0], (int) p[1], (int) p[2], (int) p[3], (int) p[4], (int) p[5]});
            a[0] = flat(c, a[0]);
            t = ggml_custom_4d(c, GGML_TYPE_F32, p[6], p[7], op == CONV ? a[1]->ne[3] : a[0]->ne[2], 1, a.data(), 3, op == CONV ? conv : each, GGML_N_TASKS_MAX, &n->ways.back());
            break;
        case PRELU: t = own(c, prelu, {a[0], a[1]}); break;
        case SCALE: t = own(c, scale, {a[0], a[1], a[2]}); break;
        case ADD: t = ggml_add(c, a[0], a[1]); break;
        case MUL: t = ggml_mul(c, a[0], a[1]); break;
        case RELU: t = ggml_relu(c, a[0]); break;
        case SIGMOID: t = ggml_sigmoid(c, a[0]); break;
        // p = stride and padding across and down, and the sizes of the kernel and of what is made
        case POOL:
        case MIDDLE:
            n->ways.push_back({(int) p[0], (int) p[1], (int) p[2], (int) p[3], (int) p[4], (int) p[5]});
            a[0] = flat(c, a[0]);
            t = ggml_custom_4d(c, GGML_TYPE_F32, p[6], p[7], a[0]->ne[2], a[0]->ne[3], a.data(), 1, op == MIDDLE ? pool<true> : pool<false>, GGML_N_TASKS_MAX, &n->ways.back());
            break;
        case NEAREST: t = ggml_interpolate(c, a[0], p[0], p[1], a[0]->ne[2], a[0]->ne[3], GGML_SCALE_MODE_NEAREST); break;
        case PAD: t = ggml_pad_ext(c, a[0], (int) p[0], (int) p[1], (int) p[2], (int) p[3], (int) p[4], (int) p[5], 0, 0); break;
        // over the fastest dimension; p[0] = the small number, as the bits of a float
        case NORM: { uint32_t bits = (uint32_t) p[0]; float eps; std::memcpy(&eps, &bits, sizeof eps); t = ggml_norm(c, flat(c, a[0]), eps); break; }
        case CONCAT: t = ggml_concat(c, a[0], a[1], (int) p[0]); break;
        case SHAPE: t = ggml_reshape_4d(c, flat(c, a[0]), p[0], p[1], p[2], p[3]); break;
        case TURN: t = ggml_cont(c, ggml_permute(c, a[0], (int) p[0], (int) p[1], (int) p[2], (int) p[3])); break;
        // rows of a times the matrix, and what is added
        case FULL: t = ggml_mul_mat(c, a[1], a[0]); if (count > 2) t = ggml_add(c, t, a[2]); break;
        case SOFTMAX: t = ggml_soft_max(c, flat(c, a[0])); break;
        case SMOOTH: t = ggml_interpolate(c, flat(c, a[0]), p[0], p[1], a[0]->ne[2], a[0]->ne[3], GGML_SCALE_MODE_BILINEAR); break;
        case CLIP: {
            const uint32_t least = (uint32_t) p[0], most = (uint32_t) p[1];
            n->ends.push_back({0, 0, 0, 0});
            std::memcpy(&n->ends.back().least, &least, sizeof least); std::memcpy(&n->ends.back().most, &most, sizeof most);
            a[0] = flat(c, a[0]);
            t = ggml_custom_4d(c, GGML_TYPE_F32, a[0]->ne[0], a[0]->ne[1], a[0]->ne[2], a[0]->ne[3], a.data(), 1, clip, GGML_N_TASKS_MAX, &n->ends.back());
            break;
        }
        case DEPTH:
            n->ends.push_back({0, 0, (int) p[0], (int) p[1]});
            a[0] = flat(c, a[0]);
            t = ggml_custom_4d(c, GGML_TYPE_F32, a[0]->ne[0] * p[0], a[0]->ne[1] * p[0], a[0]->ne[2] / (p[0] * p[0]), 1, a.data(), 1, depth, GGML_N_TASKS_MAX, &n->ends.back());
            break;
        // p[0] = how many are made one, where the middle is wanted
        case SUM: t = ggml_sum_rows(c, flat(c, a[0])); if (p[0] > 1) t = ggml_scale(c, t, 1.0f / (float) p[0]); break;
        case LESS: t = ggml_sub(c, a[0], a[1]); break;
        case OVER: t = ggml_div(c, a[0], a[1]); break;
        case SQUARE: t = ggml_sqr(c, a[0]); break;
        case ROOT: t = ggml_sqrt(c, a[0]); break;
        case GELU: t = own(c, gelu, {a[0]}); break;
        // p = the dimension, where it begins, how much of it
        case PART: {
            int64_t ne[4] = {a[0]->ne[0], a[0]->ne[1], a[0]->ne[2], a[0]->ne[3]};
            ne[p[0]] = p[2];
            t = ggml_cont(c, ggml_view_4d(c, a[0], ne[0], ne[1], ne[2], ne[3], a[0]->nb[1], a[0]->nb[2], a[0]->nb[3], (size_t) p[1] * a[0]->nb[p[0]]));
            break;
        }
        default: return -1;
    }
    n->made.push_back(t);
    return (int) n->made.size() - 1;
}

// 0: room was made, and every weight is where it belongs
int ce_net_ready(Net * n, const int * out, int count) {
    for (int i = 0; i < count; ++i) {
        ggml_tensor * t = ggml_cont(n->steps, n->made[out[i]]);
        ggml_set_output(t);
        ggml_build_forward_expand(n->graph, t);
        n->out.push_back(t);
    }
    if (!n->given.empty()) {
        n->held = ggml_backend_alloc_ctx_tensors(n->weights, n->cpu);
        if (!n->held) return 1;
        for (const auto & g : n->given) {
            float * to = (float *) g.to->data;
            const int64_t each = ggml_nelements(g.to) / (g.by ? g.parts : 1);
            if (!g.by) std::memcpy(to, g.from, ggml_nbytes(g.to));
            else for (int64_t i = 0; i < each * g.parts; ++i) to[i] = g.from[i] * g.by[i / each];
        }
        n->given.clear();
    }
    if (n->asked != 0 && n->asked != n->kept.size()) return 1;
    return ggml_gallocr_alloc_graph(n->room, n->graph) ? 0 : 1;
}

// 0: done, 1: it was stopped, 2: it failed
int ce_net_run(Net * n, const float * in) {
    // one the outputs do not ask for has no room
    if (n->in->data) ggml_backend_tensor_set(n->in, in, 0, ggml_nbytes(n->in));
    const ggml_status s = ggml_backend_graph_compute(n->cpu, n->graph);
    return s == GGML_STATUS_SUCCESS ? 0 : s == GGML_STATUS_ABORTED ? 1 : 2;
}

// how many numbers the i-th output has, and those
int64_t ce_net_size(Net * n, int i) { return ggml_nelements(n->out[i]); }
void ce_net_read(Net * n, int i, float * to) { ggml_backend_tensor_get(n->out[i], to, 0, ggml_nbytes(n->out[i])); }

}
