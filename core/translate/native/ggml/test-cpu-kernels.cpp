// The CPU batch kernel for an unpacked Q6_K matrix (docs/design/translator.md,
// Batch kernels), on Arm with i8mm: against the arithmetic done again here, to
// the bit, and against ggml's own kernel. Inputs and outputs end at pages that
// fault, so a read or a write past them stops the test.
//
//   test-cpu-kernels
//   test-cpu-kernels --time THREADS
//
// --time: no checks; the median time of Hy-MT2-1.8B's output layer (2048 x
// 120818) at batches of 8 to 64. GGML_CPU_COMMONTY=0 times ggml's own kernel.
#include "ggml.h"
#include "ggml-alloc.h"
#include "ggml-backend.h"
#include "ggml-cpu.h"
#include "ggml-common.h"
#include "quants.h"

#include <sys/mman.h>
#include <unistd.h>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>

static int failures = 0, cases = 0;
static int kernel_calls = 0;

// every call to the kernel, ggml's and ours, is counted (ld --wrap)
extern "C" void __real_ggml_commonty_q6_K_q8_K(int, int, int, float *, size_t, const void *, size_t, const void *, size_t);
extern "C" void __wrap_ggml_commonty_q6_K_q8_K(int n, int nr, int nc, float * dst, size_t ds, const void * x, size_t xs,
                                               const void * y, size_t ys) {
    __atomic_add_fetch(&kernel_calls, 1, __ATOMIC_RELAXED);
    __real_ggml_commonty_q6_K_q8_K(n, nr, nc, dst, ds, x, xs, y, ys);
}

struct Rng {
    uint64_t s;
    explicit Rng(uint64_t seed) : s(seed * 0x9E3779B97F4A7C15ull + 1) {}
    uint64_t next() {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        return s;
    }
    float unit() { return (float) ((double) (next() >> 11) / (double) (1ull << 53) * 2.0 - 1.0); } // [-1, 1]
};

// `size` bytes that end where the next page faults
struct Guarded {
    uint8_t * map;
    size_t mapped;
    uint8_t * data;
    explicit Guarded(size_t size) {
        const size_t page = (size_t) sysconf(_SC_PAGESIZE);
        mapped = (size + page - 1) / page * page + page;
        map = (uint8_t *) mmap(nullptr, mapped, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (map == MAP_FAILED || mprotect(map + mapped - page, page, PROT_NONE) != 0) {
            perror("mmap");
            exit(1);
        }
        data = map + mapped - page - size;
    }
    ~Guarded() { munmap(map, mapped); }
};

// Weights: random bytes reach every value a block can hold; `extreme` keeps to
// the ends of each range.
enum class Weights { random, extreme, zero };
static void fill_q6(block_q6_K * x, size_t blocks, Weights how, uint64_t seed) {
    Rng r(seed);
    for (size_t b = 0; b < blocks; b++) {
        uint8_t * p = (uint8_t *) &x[b];
        for (size_t i = 0; i < sizeof(block_q6_K) - sizeof(x[b].d); i++) p[i] = (uint8_t) r.next();
        if (how == Weights::extreme) {
            const uint8_t q = r.next() & 1 ? 0xFF : 0x00;
            memset(x[b].ql, q, sizeof(x[b].ql));
            memset(x[b].qh, q, sizeof(x[b].qh));
            for (auto & s : x[b].scales) s = r.next() & 1 ? 127 : -128;
        }
        const float d = how == Weights::zero ? 0.0f : how == Weights::extreme ? 8.0f : r.unit() / 16.0f;
        x[b].d = ggml_fp32_to_fp16(d);
    }
}

enum class Values { random, zero, constant, outlier, large };
static void fill_f32(float * v, size_t n, Values how, uint64_t seed) {
    Rng r(seed);
    for (size_t i = 0; i < n; i++) {
        const float x = r.unit();
        switch (how) {
            case Values::random:   v[i] = x * x * x; break;
            case Values::zero:     v[i] = 0.0f; break;
            case Values::constant: v[i] = -0.375f; break;
            case Values::outlier:  v[i] = i % 97 == 13 ? 60.0f * (x < 0 ? -1 : 1) : 0.01f * x; break;
            case Values::large:    v[i] = 50.0f * x; break;
        }
    }
}

// row . column, the scalar way: an exact integer sum for each block of 256,
// then fused float additions in block order, which the kernel also does
static float reference(const block_q6_K * x, const block_q8_K * y, int blocks, double * magnitude) {
    float sum = 0.0f;
    *magnitude = 0.0;
    for (int b = 0; b < blocks; b++) {
        int8_t a[QK_K];
        for (int half = 0; half < 2; half++) {
            const uint8_t * ql = x[b].ql + 64 * half;
            const uint8_t * qh = x[b].qh + 32 * half;
            for (int l = 0; l < 32; l++) {
                int8_t * o = a + 128 * half;
                o[l]      = (int8_t) (((ql[l] & 0xF) | (((qh[l] >> 0) & 3) << 4)) - 32);
                o[l + 32] = (int8_t) (((ql[l + 32] & 0xF) | (((qh[l] >> 2) & 3) << 4)) - 32);
                o[l + 64] = (int8_t) (((ql[l] >> 4) | (((qh[l] >> 4) & 3) << 4)) - 32);
                o[l + 96] = (int8_t) (((ql[l + 32] >> 4) | (((qh[l] >> 6) & 3) << 4)) - 32);
            }
        }
        int64_t isum = 0;
        for (int i = 0; i < QK_K; i++) isum += (int64_t) a[i] * y[b].qs[i] * x[b].scales[i / 16];
        const float d = ggml_fp16_to_fp32(x[b].d) * y[b].d;
        sum = std::fma((float) isum, d, sum);
        *magnitude += std::fabs((double) isum * d);
    }
    return sum;
}

static bool same(float a, float b) { return memcmp(&a, &b, sizeof(float)) == 0; }

// The kernel itself, on every small shape, with rows and columns further apart
// in the output than they need to be.
static void direct(int blocks, int nr, int nc, Weights w, Values v, uint64_t seed) {
    cases++;
    const int k = blocks * QK_K;
    Guarded x((size_t) nr * blocks * sizeof(block_q6_K));
    Guarded y((size_t) nc * blocks * sizeof(block_q8_K));
    fill_q6((block_q6_K *) x.data, (size_t) nr * blocks, w, seed);
    std::vector<float> column(k);
    for (int c = 0; c < nc; c++) {
        fill_f32(column.data(), k, v, seed * 131 + c);
        quantize_row_q8_K(column.data(), y.data + (size_t) c * blocks * sizeof(block_q8_K), k);
    }
    const size_t ds = (size_t) nr + 3;
    const size_t floats = (size_t) (nc - 1) * ds + nr;
    Guarded out(floats * sizeof(float));
    memset(out.data, 0x5A, floats * sizeof(float));
    float * dst = (float *) out.data;
    ggml_commonty_q6_K_q8_K(k, nr, nc, dst, ds, x.data, blocks * sizeof(block_q6_K), y.data, blocks * sizeof(block_q8_K));
    for (size_t i = 0; i < floats; i++) {
        const int c = (int) (i / ds), r = (int) (i % ds);
        if (r >= nr) {
            uint32_t bits;
            memcpy(&bits, &dst[i], 4);
            if (bits == 0x5A5A5A5Au) continue;
            printf("FAIL direct %d blocks %d x %d: wrote between columns at %zu\n", blocks, nr, nc, i);
        } else {
            double magnitude;
            const float want = reference((const block_q6_K *) x.data + (size_t) r * blocks,
                                         (const block_q8_K *) y.data + (size_t) c * blocks, blocks, &magnitude);
            if (same(dst[i], want)) continue;
            printf("FAIL direct %d blocks %d x %d: row %d column %d is %.9g, want %.9g\n", blocks, nr, nc, r, c, dst[i], want);
        }
        failures++;
        return;
    }
}

struct Graph {
    ggml_context * ctx;
    ggml_tensor * a, * b, * out;
    ggml_cgraph * graph;
    ggml_backend_buffer_t buffer;
    Graph(ggml_backend_t cpu, int k, int m, int n) {
        ggml_init_params p = { 1024 * 1024, nullptr, true };
        ctx = ggml_init(p);
        a = ggml_new_tensor_2d(ctx, GGML_TYPE_Q6_K, k, m);
        b = ggml_new_tensor_2d(ctx, GGML_TYPE_F32, k, n);
        out = ggml_mul_mat(ctx, a, b);
        graph = ggml_new_graph(ctx);
        ggml_build_forward_expand(graph, out);
        // the plain CPU buffer: nothing is repacked, as for a matrix whose rows are not a multiple of 8
        buffer = ggml_backend_alloc_ctx_tensors(ctx, cpu);
    }
    ~Graph() {
        ggml_backend_buffer_free(buffer);
        ggml_free(ctx);
    }
};

// ggml_mul_mat as llama.cpp runs it, with our kernel and then without
static void through_ggml(ggml_backend_t cpu, int k, int m, int n, Weights w, Values v, int threads, uint64_t seed) {
    cases++;
    const int blocks = k / QK_K;
    Graph g(cpu, k, m, n);
    std::vector<uint8_t> a(ggml_nbytes(g.a));
    fill_q6((block_q6_K *) a.data(), (size_t) m * blocks, w, seed);
    std::vector<float> b((size_t) k * n);
    fill_f32(b.data(), b.size(), v, seed + 1);
    ggml_backend_tensor_set(g.a, a.data(), 0, a.size());
    ggml_backend_tensor_set(g.b, b.data(), 0, b.size() * sizeof(float));
    ggml_backend_cpu_set_n_threads(cpu, threads);

    std::vector<uint8_t> y((size_t) n * blocks * sizeof(block_q8_K));
    for (int c = 0; c < n; c++) quantize_row_q8_K(&b[(size_t) c * k], &y[(size_t) c * blocks * sizeof(block_q8_K)], k);

    for (const bool ours : { true, false }) {
        if (ours) unsetenv("GGML_CPU_COMMONTY");
        else setenv("GGML_CPU_COMMONTY", "0", 1);
        kernel_calls = 0;
        if (ggml_backend_graph_compute(cpu, g.graph) != GGML_STATUS_SUCCESS) {
            printf("FAIL compute\n");
            exit(1);
        }
        std::vector<float> got((size_t) m * n);
        ggml_backend_tensor_get(g.out, got.data(), 0, got.size() * sizeof(float));
        const bool expected = ours && n >= 8;
        if ((kernel_calls > 0) != expected) {
            printf("FAIL %d x %d x %d: the kernel ran %d times\n", k, m, n, kernel_calls);
            failures++;
        }
        for (int c = 0; c < n; c++) {
            for (int r = 0; r < m; r++) {
                double magnitude;
                const float want = reference((const block_q6_K *) a.data() + (size_t) r * blocks,
                                             (const block_q8_K *) y.data() + (size_t) c * blocks, blocks, &magnitude);
                const float is = got[(size_t) c * m + r];
                // ggml's one-row kernel adds eight partial sums, so only nearly the same
                if (expected ? same(is, want) : std::fabs(is - want) <= 1e-5 * magnitude + 1e-6) continue;
                printf("FAIL %s %d x %d x %d, %d threads: row %d column %d is %.9g, want %.9g\n",
                       expected ? "ours" : "ggml's", k, m, n, threads, r, c, is, want);
                failures++;
                return;
            }
        }
    }
}

static int time_output(ggml_backend_t cpu, int threads) {
    const int k = 2048, m = 120818;
    ggml_backend_cpu_set_n_threads(cpu, threads);
    for (const int n : { 8, 16, 32, 64 }) {
        Graph g(cpu, k, m, n);
        std::vector<uint8_t> a(ggml_nbytes(g.a));
        fill_q6((block_q6_K *) a.data(), (size_t) m * (k / QK_K), Weights::random, 1);
        std::vector<float> b((size_t) k * n);
        fill_f32(b.data(), b.size(), Values::random, 2);
        ggml_backend_tensor_set(g.a, a.data(), 0, a.size());
        ggml_backend_tensor_set(g.b, b.data(), 0, b.size() * sizeof(float));
        std::vector<int64_t> us;
        for (int i = 0; i < 9; i++) {
            const int64_t start = ggml_time_us();
            ggml_backend_graph_compute(cpu, g.graph);
            us.push_back(ggml_time_us() - start);
        }
        std::sort(us.begin(), us.end());
        printf("Q6_K %d x %d, batch %2d, %d threads: %.1f ms\n", k, m, n, threads, us[us.size() / 2] / 1000.0);
    }
    return 0;
}

int main(int argc, char ** argv) {
    ggml_backend_t cpu = ggml_backend_cpu_init();
    ggml_time_init();
    if (!ggml_cpu_has_matmul_int8()) {
        printf("FAIL: built or run without i8mm, so the kernel is not there to test\n");
        return 1;
    }
    if (argc == 3 && !strcmp(argv[1], "--time")) return time_output(cpu, atoi(argv[2]));

    uint64_t seed = 1;
    for (const int blocks : { 1, 2 })
        for (const int nr : { 1, 2, 3, 15, 16, 17, 33 })
            for (const int nc : { 1, 2, 3, 4, 5, 7, 8, 15, 16, 17, 33 })
                direct(blocks, nr, nc, Weights::random, Values::random, seed++);
    for (const Weights w : { Weights::random, Weights::extreme, Weights::zero })
        for (const Values v : { Values::random, Values::zero, Values::constant, Values::outlier, Values::large })
            direct(8, 5, 11, w, v, seed++);

    for (const int m : { 1, 2, 3, 15, 16, 17, 31, 33, 127, 1000 })
        for (const int n : { 8, 9, 17, 32 })
            through_ggml(cpu, 512, m, n, Weights::random, Values::random, 1 + (m + n) % 4, seed++);
    for (const int n : { 1, 2, 7, 8, 15, 16, 31, 33, 63, 64 })
        through_ggml(cpu, 256, 222, n, Weights::random, Values::random, 4, seed++);
    for (const Weights w : { Weights::extreme, Weights::zero })
        for (const Values v : { Values::random, Values::outlier, Values::large })
            through_ggml(cpu, 2048, 64, 16, w, v, 3, seed++);
    // the model's width, and enough rows to be shared between threads in chunks
    through_ggml(cpu, 2048, 5002, 16, Weights::random, Values::random, 8, seed++);
    through_ggml(cpu, 2048, 4999, 13, Weights::random, Values::random, 8, seed++);

    printf("%d cases, %d failed\n", cases, failures);
    ggml_backend_free(cpu);
    return failures ? 1 : 0;
}
