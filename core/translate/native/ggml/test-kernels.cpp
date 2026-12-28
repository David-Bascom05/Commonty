// Every Q4_K and Q6_K matrix product on the Vulkan device, against ggml's CPU
// backend and against the arithmetic done again here (docs/design/translator.md,
// Batch kernels). Run it once for each GGML_VK_COMMONTY; 2 is our kernels, 3
// our kernels with the weights in our own layout.
//
//   test-kernels [--strict]
//   test-kernels --time
//
// --time: no checks; the median time of each of the model's matrix products
// (Hy-MT2-1.8B's shapes) on the Vulkan device at batches of 8 to 64.
//
// --strict: besides staying within int8 rounding of the CPU's result, batches of
// more than 4 must give the reference's to the last few bits. It holds for our
// kernels on a driver that rounds to fp16 to nearest (lavapipe does); ggml's
// own shaders round the weights' scales, so they can't pass it.
#include "ggml-alloc.h"
#include "ggml.h"
#include "ggml-backend.h"
#include "ggml-cpu.h"
#include "ggml-vulkan.h"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

static bool strict = false;
static bool kernels_reported = false;
static int failures = 0, cases = 0;

static void on_log(ggml_log_level level, const char * text, void *) {
    if (strstr(text, "Commonty kernels")) kernels_reported = true;
    if (level >= GGML_LOG_LEVEL_WARN || getenv("LOGALL")) fputs(text, stderr);
}

struct Rng {
    uint64_t s;
    explicit Rng(uint64_t seed) : s(seed * 0x9E3779B97F4A7C15ull + 1) {}
    float unit() { // [-1, 1]
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        return (float) ((double) (s >> 11) / (double) (1ull << 53) * 2.0 - 1.0);
    }
};

enum class Fill { random, zero, constant, outlier, small, large, zero_columns };
static const char * name(Fill f) {
    static const char * n[] = {"random", "zero", "constant", "outlier", "small", "large", "zero-columns"};
    return n[(int) f];
}

static void fill(std::vector<float> & v, size_t row, Fill how, uint64_t seed) {
    Rng r(seed);
    for (size_t i = 0; i < v.size(); i++) {
        const float x = r.unit();
        switch (how) {
            case Fill::random:       v[i] = x * x * x; break;
            case Fill::zero:         v[i] = 0.0f; break;
            case Fill::constant:     v[i] = -0.375f; break;
            case Fill::outlier:      v[i] = i % 97 == 13 ? 60.0f * (x < 0 ? -1 : 1) : 0.01f * x; break;
            case Fill::small:        v[i] = 0.01f * x; break;
            case Fill::large:        v[i] = 50.0f * x; break;
            case Fill::zero_columns: v[i] = (i / row) % 3 == 1 ? 0.0f : x; break;
        }
    }
}

struct Shape {
    ggml_type type;
    int64_t k, m, n;
    int64_t batches;   // of B
    bool per_batch_a;  // or one A for all of them
};

static bool wide = false; // GGML_VK_COMMONTY=3

static ggml_backend_buffer_type_t wide_type(ggml_backend_t backend) {
    ggml_backend_dev_t dev = ggml_backend_get_device(backend);
    auto get = (ggml_backend_dev_get_extra_bufts_t) ggml_backend_reg_get_proc_address(ggml_backend_dev_backend_reg(dev), "ggml_backend_dev_get_extra_bufts");
    ggml_backend_buffer_type_t * all = get && ggml_backend_is_vk(backend) ? get(dev) : nullptr;
    return all ? all[0] : nullptr;
}

// one mul_mat on a backend, computed `times` times; the median's milliseconds
static std::vector<float> run(ggml_backend_t backend, const Shape & s, const std::vector<uint8_t> & a, const std::vector<float> & b,
                              int times = 1, double * ms = nullptr) {
    ggml_init_params ip = {ggml_tensor_overhead() * 8 + ggml_graph_overhead(), nullptr, true};
    ggml_context * ctx = ggml_init(ip);
    ggml_tensor * ta = ggml_new_tensor_3d(ctx, s.type, s.k, s.m, s.per_batch_a ? s.batches : 1);
    ggml_tensor * tb = ggml_new_tensor_3d(ctx, GGML_TYPE_F32, s.k, s.n, s.batches);
    ggml_tensor * td = ggml_mul_mat(ctx, ta, tb);
    ggml_cgraph * graph = ggml_new_graph(ctx);
    ggml_build_forward_expand(graph, td);
    // our layout is a type of buffer of its own; it takes one A for all batches
    ggml_backend_buffer_t weights = nullptr;
    ggml_backend_buffer_type_t buft = wide && !s.per_batch_a ? wide_type(backend) : nullptr;
    if (buft) {
        weights = ggml_backend_buft_alloc_buffer(buft, ggml_backend_buft_get_alloc_size(buft, ta));
        ggml_backend_tensor_alloc(weights, ta, ggml_backend_buffer_get_base(weights));
        kernels_reported = true;
    }
    ggml_backend_buffer_t buffer = ggml_backend_alloc_ctx_tensors(ctx, backend);
    if (!buffer) {
        fprintf(stderr, "no buffer for k=%lld m=%lld\n", (long long) s.k, (long long) s.m);
        exit(1);
    }
    ggml_backend_tensor_set(ta, a.data(), 0, ggml_nbytes(ta));
    ggml_backend_tensor_set(tb, b.data(), 0, ggml_nbytes(tb));
    std::vector<float> d((size_t) ggml_nelements(td), NAN);
    std::vector<double> took;
    // a first run that is not timed: it compiles the shaders
    for (int i = 0; i < (ms ? times + 1 : times); i++) {
        const int64_t from = ggml_time_us();
        if (ggml_backend_graph_compute(backend, graph) != GGML_STATUS_SUCCESS) {
            fprintf(stderr, "the graph did not compute\n");
            exit(1);
        }
        if (i > 0) took.push_back((double) (ggml_time_us() - from) / 1000.0);
    }
    ggml_backend_tensor_get(td, d.data(), 0, ggml_nbytes(td));
    ggml_backend_buffer_free(buffer);
    if (weights) ggml_backend_buffer_free(weights);
    ggml_free(ctx);
    if (ms) {
        std::sort(took.begin(), took.end());
        *ms = took[took.size() / 2];
    }
    return d;
}

// the products a batch of Hy-MT2-1.8B Q4_K_M makes: 32 layers of each of the
// first six, then the output, whose weights are the token embeddings
static void time_model(ggml_backend_t gpu) {
    struct {
        const char * what;
        ggml_type type;
        int64_t k, m;
    } products[] = {
        {"attention q, o", GGML_TYPE_Q4_K, 2048, 2048},
        {"attention k, v", GGML_TYPE_Q4_K, 2048, 512},
        {"attention v (16 layers)", GGML_TYPE_Q6_K, 2048, 512},
        {"feed-forward gate, up", GGML_TYPE_Q4_K, 2048, 6144},
        {"feed-forward down", GGML_TYPE_Q4_K, 6144, 2048},
        {"feed-forward down (16 layers)", GGML_TYPE_Q6_K, 6144, 2048},
        {"output", GGML_TYPE_Q6_K, 2048, 120818},
    };
    printf("%-30s %-5s %6s %7s %4s %10s %8s\n", "product", "type", "k", "m", "n", "ms", "GMAC/s");
    for (const auto & p : products) {
        std::vector<float> one((size_t) p.k);
        std::vector<uint8_t> row((size_t) ggml_row_size(p.type, p.k)), a;
        fill(one, (size_t) p.k, Fill::random, 7);
        ggml_quantize_chunk(p.type, one.data(), row.data(), 0, 1, p.k, nullptr);
        a.reserve(row.size() * (size_t) p.m);
        for (int64_t i = 0; i < p.m; i++) a.insert(a.end(), row.begin(), row.end());
        for (int64_t n : {8, 16, 32, 64}) {
            std::vector<float> b((size_t) (p.k * n));
            fill(b, (size_t) p.k, Fill::random, 11);
            double ms = 0;
            run(gpu, {p.type, p.k, p.m, n, 1, false}, a, b, 9, &ms);
            printf("%-30s %-5s %6lld %7lld %4lld %10.3f %8.2f\n", p.what, ggml_type_name(p.type), (long long) p.k,
                   (long long) p.m, (long long) n, ms, (double) p.k * (double) p.m * (double) n / ms / 1e6);
        }
    }
}

// dmin times the sub-block's min, which the reference needs apart from the
// weights: Q4_K is d*scale*q - dmin*min, Q6_K has no minimum
struct block_q4 {
    ggml_fp16_t d, dmin;
    uint8_t scales[12];
    uint8_t qs[128];
};
static_assert(sizeof(block_q4) == 144, "Q4_K's block");

static float q4_min(const std::vector<uint8_t> & a, size_t row_bytes, int64_t row, int64_t sub) {
    block_q4 blk;
    memcpy(&blk, a.data() + (size_t) row * row_bytes + (size_t) (sub / 8) * sizeof blk, sizeof blk);
    const int j = (int) (sub % 8);
    const uint8_t * q = blk.scales;
    const int min = j < 4 ? q[j + 4] & 63 : (q[j + 4] >> 4) | ((q[j] >> 6) << 4);
    return ggml_fp16_to_fp32(blk.dmin) * (float) min;
}

// What the Vulkan arithmetic should give: B to int8 in blocks of 32, its scale
// and sum kept as fp16. `size` is the magnitude of what was added; `ties` what
// the answer may move by where a value of B lies so near half way between two
// int8 steps that the driver's division and rounding decide.
struct Exact {
    double value, size, ties;
};

static Exact exact(const Shape & s, const std::vector<float> & w, const std::vector<uint8_t> & a, const float * bcol, int64_t a_row) {
    const size_t row_bytes = ggml_row_size(s.type, s.k);
    Exact out = {0, 0, 0};
    for (int64_t sub = 0; sub < s.k / 32; sub++) {
        const float * x = bcol + sub * 32;
        float amax = 0;
        for (int i = 0; i < 32; i++) amax = std::max(amax, std::fabs(x[i]));
        const float d = amax / 127.0f;
        const float inv = d != 0.0f ? 1.0f / d : 0.0f;
        float sum = 0;
        double wq = 0, q_total = 0, ties = 0;
        for (int i = 0; i < 32; i++) {
            const float q = std::roundf(x[i] * inv);
            sum += q;
            q_total += q;
            const double weight = w[(size_t) (a_row * s.k + sub * 32 + i)];
            wq += weight * q;
            const float steps = x[i] * inv;
            if (std::fabs(std::fabs(steps - std::trunc(steps)) - 0.5f) < 1e-4f) ties += std::fabs(weight * d);
        }
        const double d16 = ggml_fp16_to_fp32(ggml_fp32_to_fp16(d));
        const double sumd16 = ggml_fp16_to_fp32(ggml_fp32_to_fp16(sum * d));
        const double min = s.type == GGML_TYPE_Q4_K ? q4_min(a, row_bytes, a_row, sub) : 0.0;
        // sum of d_a*scale*q_a*q_b, and the minimum's term
        const double scaled = d16 * (wq + min * q_total);
        const double offset = min * sumd16;
        out.value += scaled - offset;
        out.size += std::fabs(scaled) + std::fabs(offset);
        out.ties += ties;
    }
    return out;
}

static void check(ggml_backend_t cpu, ggml_backend_t gpu, const Shape & s, Fill fa, Fill fb, uint64_t seed) {
    cases++;
    const int64_t a_batches = s.per_batch_a ? s.batches : 1;
    std::vector<float> af((size_t) (s.k * s.m * a_batches));
    std::vector<float> b((size_t) (s.k * s.n * s.batches));
    fill(af, (size_t) s.k, fa, seed);
    fill(b, (size_t) s.k, fb, seed + 1);

    std::vector<uint8_t> a((size_t) (ggml_row_size(s.type, s.k) * s.m * a_batches));
    ggml_quantize_chunk(s.type, af.data(), a.data(), 0, s.m * a_batches, s.k, nullptr);
    std::vector<float> w(af.size());
    const auto * traits = ggml_get_type_traits(s.type);
    for (int64_t row = 0; row < s.m * a_batches; row++) {
        traits->to_float(a.data() + (size_t) row * ggml_row_size(s.type, s.k), w.data() + row * s.k, s.k);
    }

    const std::vector<float> on_cpu = run(cpu, s, a, b);
    const std::vector<float> on_gpu = run(gpu, s, a, b);

    double worst_cpu = 0, worst_exact = 0;
    const char * where = "";
    for (int64_t batch = 0; batch < s.batches; batch++) {
        const int64_t a_batch = s.per_batch_a ? batch : 0;
        for (int64_t col = 0; col < s.n; col++) {
            const float * bcol = b.data() + (batch * s.n + col) * s.k;
            // each backend rounds B to int8 in its own blocks (the CPU's are
            // 256 values for k-quants): the error bound is half a step of each
            std::vector<double> step((size_t) s.k);
            for (int64_t i = 0; i < s.k; i += 256) {
                float wide = 0;
                for (int64_t j = i; j < i + 256; j++) wide = std::max(wide, std::fabs(bcol[j]));
                for (int64_t j = i; j < i + 256; j += 32) {
                    float narrow = 0;
                    for (int64_t l = j; l < j + 32; l++) narrow = std::max(narrow, std::fabs(bcol[l]));
                    for (int64_t l = j; l < j + 32; l++) step[(size_t) l] = (narrow + wide) / 254.0;
                }
            }
            for (int64_t row = 0; row < s.m; row++) {
                const size_t at = (size_t) ((batch * s.n + col) * s.m + row);
                const int64_t a_row = a_batch * s.m + row;
                const Exact e = exact(s, w, a, bcol, a_row);
                double rounding = 0;
                for (int64_t i = 0; i < s.k; i++) rounding += std::fabs(w[(size_t) (a_row * s.k + i)]) * step[(size_t) i];

                const double got = on_gpu[at];
                // fp16 scales (1 part in 2000) and fp32 sums
                const double cpu_allows = rounding + 2e-3 * e.size + 1e-6;
                const double c = std::fabs(got - on_cpu[at]) / cpu_allows;
                // batches of 4 and fewer go to ggml's matrix-vector shader
                const double x = strict && s.n > 4 ? std::fabs(got - e.value) / (3e-5 * e.size + e.ties + 1e-6) : 0.0;
                if (std::isnan(got)) where = "not a number";
                if (c > worst_cpu) worst_cpu = c;
                if (x > worst_exact) worst_exact = x;
            }
        }
    }
    if (*where || worst_cpu > 1 || worst_exact > 1) {
        failures++;
        printf("FAIL %s k=%lld m=%lld n=%lld batches=%lld%s A=%s B=%s: cpu x%.2f, reference x%.2f %s\n",
               ggml_type_name(s.type), (long long) s.k, (long long) s.m, (long long) s.n, (long long) s.batches,
               s.per_batch_a ? " (A each)" : "", name(fa), name(fb), worst_cpu, worst_exact, where);
    }
}

int main(int argc, char ** argv) {
    bool timing = false;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--strict")) strict = true;
        else if (!strcmp(argv[i], "--time")) timing = true;
        else {
            fprintf(stderr, "test-kernels [--strict | --time]\n");
            return 1;
        }
    }
    ggml_log_set(on_log, nullptr);
    if (ggml_backend_vk_get_device_count() < 1) {
        fprintf(stderr, "test-kernels: no Vulkan device\n");
        return 1;
    }
    ggml_backend_t gpu = ggml_backend_vk_init(0);
    ggml_backend_t cpu = ggml_backend_cpu_init();
    ggml_backend_cpu_set_n_threads(cpu, 4);
    char device[256];
    ggml_backend_vk_get_device_description(0, device, sizeof device);
    printf("device: %s\n", device);

    const char * set = getenv("GGML_VK_COMMONTY");
    wide = set && !strcmp(set, "3");
    const bool ours = wide || (set && !strcmp(set, "2"));

    if (timing) {
        time_model(gpu);
        ggml_backend_free(gpu);
        ggml_backend_free(cpu);
        return ours && !kernels_reported ? 1 : 0;
    }

    uint64_t seed = 1;
    for (ggml_type type : {GGML_TYPE_Q4_K, GGML_TYPE_Q6_K}) {
        // the batch sizes, around every tile's edge
        for (int64_t n : {1, 2, 4, 5, 7, 8, 9, 12, 16, 17, 25, 31, 32, 33, 63, 64, 65}) {
            check(cpu, gpu, {type, 512, 67, n, 1, false}, Fill::random, Fill::random, seed += 2);
        }
        // rows around the tiles' edges, and one block of K
        for (int64_t m : {1, 2, 3, 31, 63, 64, 65, 127, 129, 200}) {
            check(cpu, gpu, {type, 256, m, 9, 1, false}, Fill::random, Fill::random, seed += 2);
        }
        // the model's own shapes: attention, feed-forward down, and a slice of the output
        check(cpu, gpu, {type, 2048, 512, 25, 1, false}, Fill::random, Fill::random, seed += 2);
        check(cpu, gpu, {type, 6144, 128, 64, 1, false}, Fill::random, Fill::random, seed += 2);
        check(cpu, gpu, {type, 2048, 4097, 12, 1, false}, Fill::random, Fill::random, seed += 2);
        // several batches, with one A and with one each
        check(cpu, gpu, {type, 512, 70, 11, 3, false}, Fill::random, Fill::random, seed += 2);
        check(cpu, gpu, {type, 512, 70, 11, 3, true}, Fill::random, Fill::random, seed += 2);
        check(cpu, gpu, {type, 256, 5, 33, 2, true}, Fill::random, Fill::random, seed += 2);
        // edge values, each side
        for (Fill f : {Fill::zero, Fill::constant, Fill::outlier, Fill::small, Fill::large}) {
            check(cpu, gpu, {type, 512, 65, 16, 1, false}, f, Fill::random, seed += 2);
            check(cpu, gpu, {type, 512, 65, 16, 1, false}, Fill::random, f, seed += 2);
        }
        check(cpu, gpu, {type, 512, 65, 17, 1, false}, Fill::random, Fill::zero_columns, seed += 2);
    }
    ggml_backend_free(gpu);
    ggml_backend_free(cpu);

    if (ours && !kernels_reported) {
        printf("FAIL GGML_VK_COMMONTY=2 or 3 but the device did not load the kernels\n");
        failures++;
    }
    printf("%d cases, %d failed%s\n", cases, failures, strict ? " (strict)" : "");
    return failures ? 1 : 0;
}
