// The measurements of docs/design/translator-voice-live.md: a phrase given to
// the voice in pieces, on a simulated clock.
//
//   probe MODEL.gguf MMPROJ.gguf IN.tsv OUT_DIR whole|rewind 0 [THREADS]
//
// IN.tsv (make_in.py): id, language, then "ms|text" for each piece and when it
// comes. whole: all the text before the first sound. rewind: the voice says
// what it has to its end, and goes on when more comes. The clock is the
// listener's, computing taken as free; the times printed as TIME on stderr
// (id, frames, compute ms, ms to the first piece of sound when CHUNK is set,
// ms spent reading frames again) are this computer's.
#include "llama.h"
#include "mtmd.h"
#include "mtmd-helper.h"
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>
static double now_ms() { return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now().time_since_epoch()).count(); }
static void wav(const std::string & path, const std::vector<float> & pcm) {
    FILE * f = fopen(path.c_str(), "wb");
    uint32_t data = pcm.size() * 2, riff = 36 + data, fmt = 16, rate = 24000, bytes = 48000;
    uint16_t one = 1, two = 2, bits = 16;
    fwrite("RIFF", 1, 4, f); fwrite(&riff, 4, 1, f); fwrite("WAVEfmt ", 1, 8, f); fwrite(&fmt, 4, 1, f);
    fwrite(&one, 2, 1, f); fwrite(&one, 2, 1, f); fwrite(&rate, 4, 1, f); fwrite(&bytes, 4, 1, f);
    fwrite(&two, 2, 1, f); fwrite(&bits, 2, 1, f); fwrite("data", 1, 4, f); fwrite(&data, 4, 1, f);
    for (float x : pcm) { int16_t s = lround(fmaxf(-1, fminf(1, x)) * 32767); fwrite(&s, 2, 1, f); }
    fclose(f);
}
int main(int argc, char ** argv) {
    const std::string policy = argv[5];
    const int threads = argc > 7 ? atoi(argv[7]) : 4;
    auto quiet = [](ggml_log_level l, const char * t, void *) { if (l == GGML_LOG_LEVEL_ERROR) fputs(t, stderr); };
    llama_log_set(quiet, nullptr); mtmd_helper_log_set(quiet, nullptr); ggml_backend_load_all();
    auto mp = llama_model_default_params(); mp.n_gpu_layers = 0;
    llama_model * model = llama_model_load_from_file(argv[1], mp);
    auto cp = llama_context_default_params();
    cp.n_ctx = 2048; cp.n_batch = cp.n_ubatch = 512; cp.n_threads = cp.n_threads_batch = threads;
    cp.embeddings = true; cp.pooling_type = LLAMA_POOLING_TYPE_NONE;
    llama_context * lctx = llama_init_from_model(model, cp);
    auto pp = mtmd_context_params_default(); pp.use_gpu = false; pp.n_threads = threads; pp.print_timings = false;
    mtmd_context * mctx = mtmd_init_from_file(argv[2], model, pp);
    auto * gen = mtmd_helper_gen_audio_init(lctx, mctx);
    const llama_vocab * vocab = llama_model_get_vocab(model);
    std::ifstream in(argv[3]);
    std::string line;
    while (std::getline(in, line)) {
        std::istringstream ss(line);
        std::string id, lang, piece;
        std::getline(ss, id, '\t'); std::getline(ss, lang, '\t');
        std::vector<std::pair<double, std::string>> parts;
        while (std::getline(ss, piece, '\t')) {
            auto bar = piece.find('|');
            parts.push_back({atof(piece.substr(0, bar).c_str()), piece.substr(bar + 1)});
        }
        std::string all, first = parts[0].second;
        for (auto & p : parts) all += p.second;
        auto * speaker = mtmd_gen_audio_get_voice(mctx, lang == "en" ? "ryan" : "serena");
        llama_memory_clear(llama_get_memory(lctx), true);
        mtmd_helper_gen_audio_reset(gen);
        auto inp = mtmd_helper_gen_audio_inp_default();
        inp.stream = getenv("CHUNK") != nullptr; inp.out_type = MTMD_HELPER_GEN_AUDIO_OUTTYPE_PCM;
        const std::string & text = policy == "whole" ? all : first;
        inp.prompt = text.c_str(); inp.prompt_len = text.size();
        inp.text_open = policy != "whole";
        inp.speaker_ref = speaker; inp.lang = lang == "en" ? "english" : "chinese"; inp.seed = 1;
        const double c0 = now_ms();
        double c_first = 0, c_redo = 0;
        const int chunk = getenv("CHUNK") ? atoi(getenv("CHUNK")) : 0;
        int waiting_frames = 0;
        auto take = [&]() { const char * d; size_t len; int32_t rate; int64_t ns; mtmd_helper_gen_audio_flush(gen); mtmd_helper_gen_audio_get_output(gen, &rate, &d, &len, &ns); waiting_frames = 0; };
        if (mtmd_helper_gen_audio_set_input(gen, &inp) != 0) return 2;
        while (mtmd_helper_gen_audio_step_prompt(gen, 512) > 0) {}
        llama_sampler * s = llama_sampler_chain_init(llama_sampler_chain_default_params());
        int32_t n = 0; const llama_token * sup = llama_vocab_get_suppress_tokens(vocab, &n);
        std::vector<llama_logit_bias> bias;
        for (int i = 0; i < n; i++) bias.push_back({sup[i], -INFINITY});
        llama_sampler_chain_add(s, llama_sampler_init_logit_bias(llama_vocab_n_tokens(vocab), bias.size(), bias.data()));
        llama_sampler_chain_add(s, llama_sampler_init_penalties(llama_vocab_n_tokens(vocab), -1, 1.05f, 0, 0));
        llama_sampler_chain_add(s, llama_sampler_init_top_k(50));
        llama_sampler_chain_add(s, llama_sampler_init_temp(0.9f));
        llama_sampler_chain_add(s, llama_sampler_init_dist(1));
        // the listener's clock starts when the first piece arrives
        const double t0 = parts[0].first;
        double now = t0;
        size_t next = 1;
        std::vector<float> heard;
        std::vector<std::pair<int, int>> holds; // frame index, ms
        llama_token code = llama_sampler_sample(s, lctx, -1);
        const float * state = llama_get_embeddings_ith(lctx, -1);
        int frames = 0, tokens = 1, pads = 0;
        bool stop = false, ended = false, cut = false;
        // the first token is in the prompt
        std::vector<llama_token> tmp(all.size() + 16);
        const int total_tokens = llama_tokenize(vocab, all.c_str(), all.size(), tmp.data(), tmp.size(), false, false);
        const float * h = nullptr;
        // "rewind": speak what is known to its end, wait there, go on
        auto push = [&](size_t k) {
            const std::string & w = parts[k].second;
            ended = k + 1 == parts.size();
            const float * again = nullptr;
            const double r0 = now_ms();
            if (mtmd_helper_gen_audio_push_text(gen, w.c_str(), w.size(), ended, &again) != 0) exit(3);
            c_redo += now_ms() - r0;
            if (again) { state = again; code = llama_sampler_sample(s, lctx, -1); pads++; }
        };
        const float * none = nullptr;
        if (policy != "whole" && parts.size() == 1) mtmd_helper_gen_audio_push_text(gen, "", 0, true, &none), ended = true;
        while (!stop) {
            if (frames > 900) { cut = true; break; }
            if (policy != "whole") while (next < parts.size() && parts[next].first <= now) push(next++);
            if (mtmd_helper_gen_audio_step_gen(gen, code, state, &h, &stop) != 0) return 4;
            if (!h) {
                if (policy == "whole" || ended) break;
                // the known words are said: wait for the next
                stop = false;
                const double until = std::max(now, parts[next].first);
                holds.push_back({frames, (int) (until - now)});
                mtmd_helper_gen_audio_flush(gen);
                now = until;
                push(next++);
                continue;
            }
            frames++; now += 80;
            if (chunk && ++waiting_frames >= (c_first == 0 ? 2 : chunk)) { take(); if (c_first == 0) c_first = now_ms() - c0; }
            state = h;
            code = llama_sampler_sample(s, lctx, -1);
        }
        mtmd_helper_gen_audio_flush(gen);
        fprintf(stderr, "TIME %s %d %.0f %.0f %.0f\n", id.c_str(), frames, now_ms() - c0, c_first, c_redo);
        const char * d; size_t len; int32_t rate; int64_t ns;
        mtmd_helper_gen_audio_get_output(gen, &rate, &d, &len, &ns);
        const float * f = (const float *) d;
        // silence goes where the voice was held
        std::vector<float> out;
        size_t at = 0;
        for (auto & hd : holds) {
            const size_t upto = std::min<size_t>(hd.first * 1920, ns);
            out.insert(out.end(), f + at, f + upto);
            at = upto;
            out.insert(out.end(), (size_t) hd.second * 24, 0.0f);
        }
        out.insert(out.end(), f + at, f + ns);
        wav(std::string(argv[4]) + "/" + id + ".wav", out);
        int held = 0;
        for (auto & hd : holds) held += hd.second;
        const bool early = policy != "whole" && next < parts.size();
        printf("{\"id\":\"%s\",\"frames\":%d,\"held_ms\":%d,\"holds\":%zu,\"pads\":%d,\"tokens\":%d,\"ended_early\":%s,\"cut\":%s,\"given\":%zu}\n",
               id.c_str(), frames, held, holds.size(), pads, total_tokens, early ? "true" : "false", cut ? "true" : "false", next);
        fflush(stdout);
        llama_sampler_free(s);
        mtmd_bitmap_free(speaker);
    }
}
