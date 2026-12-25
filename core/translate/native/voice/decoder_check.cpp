// The sound decoder in pieces gives the sound of the decoder at once
// (llama/qwen3tts.patch): the same codes, decoded in batches of each size,
// compared with batches of 72, the only size llama.cpp decodes unpatched.
//
//   decoder_check MODEL.gguf MMPROJ-f16.gguf [--threads 4]
//
// It passes if every difference is FLOOR_DB below the sound: what is left is
// floating-point rounding, which the CPU's attention kernel changes with the
// number of frames. Give it an F16 or F32 mmproj. With Q8_0 weights ggml also
// rounds each layer's input to 8 bits, which turns that last bit into the
// model's own quantisation noise (about 30 dB down), whatever the batches.
// The codes are made up from a fixed seed, so no voice has to be run.
#include "llama.h"
#include "mtmd.h"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <random>
#include <vector>

static constexpr int CODEBOOKS = 16;
static constexpr int FRAMES = 200; // far past the decoder's window of 72
static constexpr double FLOOR_DB = 55;

static std::vector<float> decode(mtmd_context * ctx, const std::vector<int32_t> & codes, int size) {
    mtmd_gen_state * state = mtmd_gen_state_init(ctx, mtmd_gen_state_params_default());
    std::vector<float> pcm;
    for (int at = 0; at < FRAMES; at += size) {
        mtmd_gen_inp in = mtmd_gen_inp_default(ctx);
        in.type = MTMD_GEN_PROCESS_TYPE_GEN_WAV;
        in.codes = const_cast<int32_t *>(codes.data()) + at * CODEBOOKS;
        in.n_codes = (size_t) std::min(size, FRAMES - at) * CODEBOOKS;
        mtmd_gen_out out{};
        if (!state || mtmd_gen_audio_process(ctx, state, &in, &out) != 0) {
            fprintf(stderr, "decoder_check: decoding failed\n");
            exit(1);
        }
        pcm.insert(pcm.end(), out.audio, out.audio + out.n_samples);
    }
    mtmd_gen_state_free(state);
    return pcm;
}

int main(int argc, char ** argv) {
    int threads = 4;
    if (argc == 5 && !strcmp(argv[3], "--threads")) threads = atoi(argv[4]);
    else if (argc != 3) { fprintf(stderr, "usage: decoder_check MODEL.gguf MMPROJ.gguf [--threads N]\n"); return 1; }
    llama_log_set([](ggml_log_level, const char *, void *) {}, nullptr);
    mtmd_log_set([](ggml_log_level, const char *, void *) {}, nullptr);
    ggml_backend_load_all();
    llama_model * model = llama_model_load_from_file(argv[1], llama_model_default_params());
    auto pp = mtmd_context_params_default();
    pp.use_gpu = false;
    pp.n_threads = threads;
    pp.print_timings = false;
    mtmd_context * ctx = model ? mtmd_init_from_file(argv[2], model, pp) : nullptr;
    if (!ctx) { fprintf(stderr, "decoder_check: no voice\n"); return 1; }

    std::mt19937 random(1);
    std::vector<int32_t> codes(FRAMES * CODEBOOKS);
    // every codebook of the model has at least this many entries
    for (auto & c : codes) c = (int32_t) (random() % 2048);

    const std::vector<float> whole = decode(ctx, codes, 72);
    int failed = whole.empty();
    for (int size : {1, 3, 4, 12, 29, 30, 54, 71}) {
        const std::vector<float> pieces = decode(ctx, codes, size);
        double worst = 0, noise = 0, signal = 0;
        for (size_t i = 0; i < whole.size() && i < pieces.size(); i++) {
            const double d = (double) whole[i] - pieces[i];
            worst = std::max(worst, std::fabs(d));
            noise += d * d;
            signal += (double) whole[i] * whole[i];
        }
        const double below = noise > 0 ? 10 * std::log10(signal / noise) : 999.0;
        const bool same = pieces.size() == whole.size() && below >= FLOOR_DB;
        failed += !same;
        printf("batches of %2d: %zu of %zu samples, difference %.1f dB below the sound, worst %.6f%s\n", size, pieces.size(),
               whole.size(), below, worst, same ? "" : "  FAILED");
    }
    mtmd_free(ctx);
    llama_model_free(model);
    return failed ? 1 : 0;
}
