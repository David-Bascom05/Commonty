// The translator's voice as one running utterance: Qwen3-TTS-0.6B over
// llama.cpp with llama/qwen3tts.patch, its text given while it speaks
// (docs/design/translator-voice-live.md). A prototype as a program:
//
//   speak MODEL.gguf MMPROJ.gguf [--threads 4] [--voice-en ryan] [--voice-zh serena] [--seed 1]
//
// One JSON request a line in, one JSON answer a line out:
//
//   {"lang": "en", "text": "We also", "last": false}   begins an utterance
//   {"text": " hope to", "last": false}                goes on with it
//   {"pull": 1}                                        the next frames, 80 ms each
//
// The first two answer {"ok": true}. A pull answers {"samples": N, "state": S}
// and then N samples of 16-bit sound, 24,000 a second; S is "speaking",
// "waiting" (all that was given is said) or "over". The silence a voice begins
// with is left out. Nothing is read from or written to a file but the models.
#include "llama.h"
#include "mtmd.h"
#include "mtmd-helper.h"
#include "nlohmann/json.hpp"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

using json = nlohmann::json;

static constexpr int CONTEXT = 2048;
static constexpr int BATCH = 512;
static constexpr int FRAME = 1920;                  // samples
static constexpr size_t LONGEST_TEXT = 600;         // bytes of one utterance
static constexpr size_t LONGEST_LINE = 4096;
static constexpr float SILENT = 0.01f;              // of full scale
static constexpr int KEPT_SILENCE = FRAME / 2;

static std::vector<llama_token> cut(const llama_vocab * vocab, const std::string & s, bool marks) {
    std::vector<llama_token> out(s.size() + 8);
    int n = llama_tokenize(vocab, s.data(), (int) s.size(), out.data(), (int) out.size(), false, marks);
    out.resize(std::max(n, 0));
    return out;
}

// What is to be spoken came from what someone said, and must stay words. The
// model's marks all look like <this> or <|this|>, so the angle brackets go;
// that no mark is left is then checked against the model's own tokenizer.
static std::string words_only(const llama_vocab * vocab, std::string text) {
    for (char & c : text) {
        if (c == '<' || c == '>' || (unsigned char) c < 0x20) c = ' ';
    }
    if (cut(vocab, text, true) != cut(vocab, text, false)) throw std::runtime_error("the text holds a model mark");
    return text;
}

struct Voice {
    llama_context * lctx = nullptr;
    mtmd_context * mctx = nullptr;
    const llama_vocab * vocab = nullptr;
    mtmd_helper_gen_audio * gen = nullptr;
    std::string voice_en = "ryan", voice_zh = "serena";
    uint32_t seed = 1;

    // the running utterance
    std::unique_ptr<llama_sampler, void (*)(llama_sampler *)> smpl{nullptr, llama_sampler_free};
    bool active = false, last = false, waiting = false, heard = false;
    llama_token code = 0;
    const float * state = nullptr;
    size_t bytes = 0;
    int frames = 0;

    llama_sampler * sampler() const {
        // the model's generation_config.json
        llama_sampler * s = llama_sampler_chain_init(llama_sampler_chain_default_params());
        int32_t n = 0;
        const llama_token * suppressed = llama_vocab_get_suppress_tokens(vocab, &n);
        std::vector<llama_logit_bias> bias;
        for (int32_t i = 0; i < n; i++) bias.push_back({suppressed[i], -INFINITY});
        llama_sampler_chain_add(s, llama_sampler_init_logit_bias(llama_vocab_n_tokens(vocab), (int32_t) bias.size(), bias.data()));
        llama_sampler_chain_add(s, llama_sampler_init_penalties(llama_vocab_n_tokens(vocab), -1, 1.05f, 0.0f, 0.0f));
        llama_sampler_chain_add(s, llama_sampler_init_top_k(50));
        llama_sampler_chain_add(s, llama_sampler_init_temp(0.9f));
        llama_sampler_chain_add(s, llama_sampler_init_dist(seed));
        return s;
    }

    void begin(const std::string & lang, const std::string & text, bool ends) {
        if (lang != "en" && lang != "zh") throw std::runtime_error("no voice for that language");
        const std::string & name = lang == "en" ? voice_en : voice_zh;
        std::unique_ptr<mtmd_bitmap, void (*)(mtmd_bitmap *)> speaker(mtmd_gen_audio_get_voice(mctx, name.c_str()), mtmd_bitmap_free);
        if (!speaker) throw std::runtime_error("the model has no voice " + name);

        llama_memory_clear(llama_get_memory(lctx), true);
        mtmd_helper_gen_audio_reset(gen);
        mtmd_helper_gen_audio_inp inp = mtmd_helper_gen_audio_inp_default();
        inp.stream = true;
        inp.out_type = MTMD_HELPER_GEN_AUDIO_OUTTYPE_PCM;
        inp.prompt = text.c_str();
        inp.prompt_len = text.size();
        // all of it at once: the model's whole-phrase way, which speaks faster
        inp.text_open = !ends;
        inp.speaker_ref = speaker.get();
        inp.lang = lang == "en" ? "english" : "chinese";
        inp.seed = seed;
        if (mtmd_helper_gen_audio_set_input(gen, &inp) != 0) throw std::runtime_error("the voice did not take the text");
        for (int32_t left = 1; left > 0;) {
            left = mtmd_helper_gen_audio_step_prompt(gen, BATCH);
            if (left < 0) throw std::runtime_error("the voice could not read the text");
        }
        smpl.reset(sampler());
        code = llama_sampler_sample(smpl.get(), lctx, -1);
        state = llama_get_embeddings_ith(lctx, -1);
        active = true;
        last = ends;
        waiting = heard = false;
        bytes = text.size();
        frames = 0;
    }

    void add(const std::string & text, bool ends) {
        if (!active || last) throw std::runtime_error("no utterance is open");
        const float * again = nullptr;
        if (mtmd_helper_gen_audio_push_text(gen, text.data(), text.size(), ends, &again) != 0) {
            throw std::runtime_error("the voice did not take the text");
        }
        if (again) state = again;
        // what was drawn as the end of what was known is drawn again
        if (again || waiting) code = llama_sampler_sample(smpl.get(), lctx, -1);
        waiting = false;
        last = ends;
        bytes += text.size();
    }

    json say(const json & q) {
        const bool ends = q.value("last", false);
        std::string text = q.at("text");
        if (text.size() + (active && !q.contains("lang") ? bytes : 0) > LONGEST_TEXT) {
            throw std::runtime_error("too long to say in one utterance");
        }
        text = words_only(vocab, text);
        if (q.contains("lang")) {
            if (text.find_first_not_of(' ') == std::string::npos) throw std::runtime_error("nothing to say");
            begin(q.at("lang"), text, ends);
        } else {
            add(text, ends);
        }
        return {{"ok", true}};
    }

    std::vector<int16_t> pull(int wanted) {
        // a runaway voice is stopped: about three times what the words need
        const int most = (int) std::min<size_t>(60 + 3 * bytes, mtmd_helper_gen_audio_max_frames(gen));
        for (int i = 0; i < wanted && active && !waiting; i++) {
            const float * next = nullptr;
            bool stop = false;
            if (frames >= most) {
                active = false;
                break;
            }
            if (mtmd_helper_gen_audio_step_gen(gen, code, state, &next, &stop) != 0) throw std::runtime_error("the voice could not go on");
            if (!next) {
                (last ? active : waiting) = !last;
                break;
            }
            frames++;
            state = next;
            code = llama_sampler_sample(smpl.get(), lctx, -1);
        }
        const char * data = nullptr;
        size_t len = 0;
        int64_t samples = 0;
        int32_t rate = 0;
        if (mtmd_helper_gen_audio_flush(gen) != 0 || mtmd_helper_gen_audio_get_output(gen, &rate, &data, &len, &samples) != 0) {
            throw std::runtime_error("no sound came");
        }
        const float * f = (const float *) data;
        int64_t from = 0;
        if (!heard) {
            while (from < samples && std::fabs(f[from]) < SILENT) from++;
            heard = from < samples;
            from = std::max<int64_t>(0, from - (heard ? KEPT_SILENCE : 0));
        }
        std::vector<int16_t> pcm;
        for (int64_t i = from; i < samples; i++) {
            pcm.push_back((int16_t) std::lround(std::max(-1.0f, std::min(1.0f, f[i])) * 32767.0f));
        }
        return pcm;
    }
};

int main(int argc, char ** argv) {
    Voice v;
    int threads = 4;
    for (int i = 3; i < argc; i++) {
        const std::string flag = argv[i];
        if (i + 1 >= argc) { fprintf(stderr, "speak: %s needs a value\n", argv[i]); return 1; }
        const char * value = argv[++i];
        if (flag == "--threads") threads = atoi(value);
        else if (flag == "--voice-en") v.voice_en = value;
        else if (flag == "--voice-zh") v.voice_zh = value;
        else if (flag == "--seed") v.seed = (uint32_t) strtoul(value, nullptr, 10);
        else { fprintf(stderr, "speak: unknown %s\n", flag.c_str()); return 1; }
    }
    if (argc < 3 || threads < 1) {
        fprintf(stderr, "usage: speak MODEL.gguf MMPROJ.gguf [options]\n");
        return 1;
    }
    auto errors = [](ggml_log_level level, const char * text, void *) {
        if (level == GGML_LOG_LEVEL_ERROR) fputs(text, stderr);
    };
    llama_log_set(errors, nullptr);
    mtmd_helper_log_set(errors, nullptr);
    ggml_backend_load_all();
    auto mp = llama_model_default_params();
    mp.n_gpu_layers = 0;
    llama_model * model = llama_model_load_from_file(argv[1], mp);
    if (!model) { fprintf(stderr, "speak: no model\n"); return 1; }
    auto cp = llama_context_default_params();
    cp.n_ctx = CONTEXT;
    cp.n_batch = cp.n_ubatch = BATCH;
    cp.n_threads = cp.n_threads_batch = threads;
    cp.embeddings = true; // each frame's state goes to the code predictor
    cp.pooling_type = LLAMA_POOLING_TYPE_NONE;
    v.lctx = llama_init_from_model(model, cp);
    v.vocab = llama_model_get_vocab(model);
    auto pp = mtmd_context_params_default();
    pp.use_gpu = false;
    pp.n_threads = threads;
    pp.print_timings = false;
    v.mctx = v.lctx ? mtmd_init_from_file(argv[2], model, pp) : nullptr;
    v.gen = v.mctx ? mtmd_helper_gen_audio_init(v.lctx, v.mctx) : nullptr;
    if (!v.gen) { fprintf(stderr, "speak: not a voice\n"); return 1; }
    std::cout << json{{"ready", true}}.dump() << std::endl;

    std::string line;
    while (std::getline(std::cin, line)) {
        try {
            if (line.size() > LONGEST_LINE) throw std::runtime_error("too long a request");
            const json q = json::parse(line);
            if (q.contains("pull")) {
                const std::vector<int16_t> pcm = v.pull(q.at("pull"));
                const char * at = !v.active ? "over" : v.waiting ? "waiting" : "speaking";
                std::cout << json{{"samples", pcm.size()}, {"state", at}}.dump() << '\n';
                std::cout.write((const char *) pcm.data(), (std::streamsize) (pcm.size() * sizeof(int16_t)));
                std::cout.flush();
            } else {
                std::cout << v.say(q).dump() << std::endl;
            }
        } catch (const json::exception &) {
            // its message quotes the request, which holds what was said
            std::cout << json{{"error", "not a request"}}.dump() << std::endl;
        } catch (const std::exception & x) {
            std::cout << json{{"error", x.what()}}.dump(-1, ' ', false, json::error_handler_t::replace) << std::endl;
        }
    }
    mtmd_helper_gen_audio_free(v.gen);
    mtmd_free(v.mctx);
    llama_free(v.lctx);
    llama_model_free(model);
    return 0;
}
