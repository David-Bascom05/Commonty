// The translator's voice over llama.cpp (docs/design/translator-voice.md):
// Qwen3-TTS-0.6B, turned into sound a few frames at a time, so it starts
// before the phrase is finished. A program for the benchmark: one JSON
// request a line in, one answer a line out (src/engines/process.rs, speak).
//
//   tts MODEL.gguf MMPROJ.gguf [--threads 4] [--gpu-layers 0] [--first 2] [--chunk 24]
//       [--seed 1] [--voice-en ryan] [--voice-zh serena] [--speaker REC.wav]
//       [--wav-dir DIR]
//
// --first, --chunk: frames (80 ms each) in the first piece of sound and in the
// later ones; at most 72. --voice-*: a CustomVoice model's speakers.
// --speaker: clone the voice of a recording, with the Base model, from the
// speaker encoder's numbers alone (giving its transcript too was slower and
// worse). For measuring: the app takes no file for a voice
// (docs/design/translator-voice.md, Your own voice). --wav-dir: also writes
// each phrase as DIR/0000.wav and so on.
//
// An answer: first_ms (to the first sound), audio_ms, total_ms (to the last),
// stall_ms (how long playback started at first_ms would have waited for more),
// frames, and cut (the phrase ran past its longest and was stopped).
#include "llama.h"
#include "mtmd.h"
#include "mtmd-helper.h"
#include "nlohmann/json.hpp"

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

using json = nlohmann::json;

static constexpr int CONTEXT = 2048;
static constexpr int BATCH = 512;
static constexpr int WINDOW = 72;              // the sound decoder's longest batch
static constexpr size_t LONGEST_TEXT = 600;    // bytes; a phrase is far shorter
static constexpr size_t LONGEST_LINE = 1 << 16;

static double now_ms() {
    using namespace std::chrono;
    return duration<double, std::milli>(steady_clock::now().time_since_epoch()).count();
}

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

static void write_wav(const std::string & path, const std::vector<float> & pcm, uint32_t rate) {
    FILE * f = fopen(path.c_str(), "wb");
    if (!f) throw std::runtime_error("cannot write " + path);
    const uint32_t data = (uint32_t) pcm.size() * 2, riff = 36 + data, fmt = 16, bytes = rate * 2;
    const uint16_t one = 1, two = 2, bits = 16;
    bool ok = fwrite("RIFF", 1, 4, f) == 4;
    auto put = [&](const void * p, size_t n) { ok = ok && fwrite(p, 1, n, f) == n; };
    put(&riff, 4), put("WAVEfmt ", 8), put(&fmt, 4), put(&one, 2), put(&one, 2), put(&rate, 4), put(&bytes, 4);
    put(&two, 2), put(&bits, 2), put("data", 4), put(&data, 4);
    for (float x : pcm) {
        const int16_t s = (int16_t) std::lround(std::max(-1.0f, std::min(1.0f, x)) * 32767.0f);
        put(&s, 2);
    }
    if (fclose(f) != 0 || !ok) throw std::runtime_error("cannot write " + path);
}

struct Options {
    int threads = 4, gpu = 0, first = 2, chunk = 24;
    uint32_t seed = 1;
    std::string voice_en = "ryan", voice_zh = "serena", speaker, wav_dir;
};

struct Voice {
    Options opt;
    llama_context * lctx = nullptr;
    mtmd_context * mctx = nullptr;
    const llama_vocab * vocab = nullptr;
    mtmd_helper_gen_audio * gen = nullptr;
    mtmd_bitmap * cloned = nullptr;
    int spoken = 0;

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
        llama_sampler_chain_add(s, llama_sampler_init_dist(opt.seed));
        return s;
    }

    json speak(const std::string & lang, const std::string & asked) {
        const double started = now_ms();
        if (lang != "en" && lang != "zh") throw std::runtime_error("no voice for that language");
        if (asked.size() > LONGEST_TEXT) throw std::runtime_error("too long to say in one phrase");
        const std::string text = words_only(vocab, asked);
        if (text.find_first_not_of(' ') == std::string::npos) throw std::runtime_error("nothing to say");

        std::unique_ptr<mtmd_bitmap, void (*)(mtmd_bitmap *)> own(nullptr, mtmd_bitmap_free);
        mtmd_bitmap * speaker = cloned;
        if (!speaker) {
            const std::string & name = lang == "en" ? opt.voice_en : opt.voice_zh;
            own.reset(mtmd_gen_audio_get_voice(mctx, name.c_str()));
            if (!(speaker = own.get())) throw std::runtime_error("the model has no voice " + name);
        }

        // one phrase at a time, from an empty memory
        llama_memory_clear(llama_get_memory(lctx), true);
        mtmd_helper_gen_audio_reset(gen);
        mtmd_helper_gen_audio_inp inp = mtmd_helper_gen_audio_inp_default();
        inp.stream = true;
        inp.out_type = MTMD_HELPER_GEN_AUDIO_OUTTYPE_PCM;
        inp.prompt = text.c_str();
        inp.prompt_len = text.size();
        inp.speaker_ref = speaker;
        inp.lang = lang == "en" ? "english" : "chinese";
        inp.seed = opt.seed;
        if (mtmd_helper_gen_audio_set_input(gen, &inp) != 0) throw std::runtime_error("the voice did not take the text");
        for (int32_t left = 1; left > 0;) {
            left = mtmd_helper_gen_audio_step_prompt(gen, BATCH);
            if (left < 0) throw std::runtime_error("the voice could not read the text");
        }

        std::vector<float> pcm;
        double first_ms = 0, plays_until = 0, stall_ms = 0;
        int32_t rate = 24000;
        auto take = [&]() {
            const char * data = nullptr;
            size_t len = 0;
            int64_t samples = 0;
            if (mtmd_helper_gen_audio_flush(gen) != 0 || mtmd_helper_gen_audio_get_output(gen, &rate, &data, &len, &samples) != 0) {
                throw std::runtime_error("no sound came");
            }
            if (samples <= 0) return;
            const float * f = (const float *) data;
            pcm.insert(pcm.end(), f, f + samples);
            // playback that began with the first piece, waiting whenever it ran dry
            const double at = now_ms() - started;
            if (first_ms == 0) first_ms = plays_until = at;
            stall_ms += std::max(0.0, at - plays_until);
            plays_until = std::max(at, plays_until) + 1000.0 * samples / rate;
        };

        // a runaway voice is stopped: about three times what the words need
        const int most = (int) std::min<size_t>(50 + 3 * text.size(), mtmd_helper_gen_audio_max_frames(gen));
        std::unique_ptr<llama_sampler, void (*)(llama_sampler *)> smpl(sampler(), llama_sampler_free);
        llama_token code = llama_sampler_sample(smpl.get(), lctx, -1);
        const float * state = llama_get_embeddings_ith(lctx, -1);
        int frames = 0, waiting = 0;
        bool stop = false, was_cut = false;
        while (!stop) {
            if (frames >= most) { was_cut = true; break; }
            const float * next = nullptr;
            if (mtmd_helper_gen_audio_step_gen(gen, code, state, &next, &stop) != 0) throw std::runtime_error("the voice could not go on");
            if (!next) break;
            frames++;
            if (++waiting >= (first_ms == 0 ? opt.first : opt.chunk)) take(), waiting = 0;
            state = next;
            code = llama_sampler_sample(smpl.get(), lctx, -1);
        }
        take();
        const double total_ms = now_ms() - started;
        if (!opt.wav_dir.empty()) {
            char name[32];
            snprintf(name, sizeof name, "/%04d.wav", spoken);
            write_wav(opt.wav_dir + name, pcm, (uint32_t) rate);
        }
        spoken++;
        return {{"first_ms", first_ms == 0 ? total_ms : first_ms}, {"audio_ms", 1000.0 * pcm.size() / rate},
                {"total_ms", total_ms}, {"stall_ms", stall_ms}, {"frames", frames}, {"cut", was_cut}};
    }
};

int main(int argc, char ** argv) {
    Voice v;
    Options & o = v.opt;
    for (int i = 3; i < argc; i++) {
        const std::string flag = argv[i];
        if (i + 1 >= argc) { fprintf(stderr, "tts: %s needs a value\n", argv[i]); return 1; }
        const char * value = argv[++i];
        if (flag == "--threads") o.threads = atoi(value);
        else if (flag == "--gpu-layers") o.gpu = atoi(value);
        else if (flag == "--first") o.first = atoi(value);
        else if (flag == "--chunk") o.chunk = atoi(value);
        else if (flag == "--seed") o.seed = (uint32_t) strtoul(value, nullptr, 10);
        else if (flag == "--voice-en") o.voice_en = value;
        else if (flag == "--voice-zh") o.voice_zh = value;
        else if (flag == "--speaker") o.speaker = value;
        else if (flag == "--wav-dir") o.wav_dir = value;
        else { fprintf(stderr, "tts: unknown %s\n", flag.c_str()); return 1; }
    }
    if (argc < 3 || o.threads < 1 || o.first < 1 || o.first > WINDOW || o.chunk < 1 || o.chunk > WINDOW) {
        fprintf(stderr, "usage: tts MODEL.gguf MMPROJ.gguf [options]\n");
        return 1;
    }
    auto errors = [](ggml_log_level level, const char * text, void *) {
        if (level == GGML_LOG_LEVEL_ERROR) fputs(text, stderr);
    };
    llama_log_set(errors, nullptr);
    mtmd_helper_log_set(errors, nullptr);
    ggml_backend_load_all();
    auto mp = llama_model_default_params();
    mp.n_gpu_layers = o.gpu;
    llama_model * model = llama_model_load_from_file(argv[1], mp);
    if (!model) { fprintf(stderr, "tts: no model\n"); return 1; }
    auto cp = llama_context_default_params();
    cp.n_ctx = CONTEXT;
    cp.n_batch = cp.n_ubatch = BATCH;
    cp.n_threads = cp.n_threads_batch = o.threads;
    cp.embeddings = true; // each frame's state goes to the code predictor
    cp.pooling_type = LLAMA_POOLING_TYPE_NONE;
    v.lctx = llama_init_from_model(model, cp);
    v.vocab = llama_model_get_vocab(model);
    auto pp = mtmd_context_params_default();
    pp.use_gpu = o.gpu > 0;
    pp.n_threads = o.threads;
    pp.print_timings = false;
    v.mctx = v.lctx ? mtmd_init_from_file(argv[2], model, pp) : nullptr;
    v.gen = v.mctx ? mtmd_helper_gen_audio_init(v.lctx, v.mctx) : nullptr;
    if (!v.gen) { fprintf(stderr, "tts: not a voice\n"); return 1; }
    if (!o.speaker.empty()) {
        v.cloned = mtmd_helper_bitmap_init_from_file(v.mctx, o.speaker.c_str(), false, mtmd_helper_init_opt_default()).bitmap;
        if (!v.cloned) { fprintf(stderr, "tts: cannot read the recording\n"); return 1; }
    }

    // a phrase nobody hears, so the first request is not slower; only then ready
    try {
        std::string wavs;
        wavs.swap(o.wav_dir);
        v.speak("en", "Hello.");
        v.speak("zh", "你好。");
        wavs.swap(o.wav_dir);
        v.spoken = 0;
    } catch (const std::exception & x) {
        fprintf(stderr, "tts: %s\n", x.what());
        return 1;
    }
    std::cout << json{{"ready", true}}.dump() << std::endl;

    std::string line;
    while (std::getline(std::cin, line)) {
        try {
            if (line.size() > LONGEST_LINE) throw std::runtime_error("too long a request");
            const json q = json::parse(line);
            std::cout << v.speak(q.at("lang"), q.at("text")).dump() << std::endl;
        } catch (const std::exception & x) {
            std::cout << json{{"error", x.what()}}.dump(-1, ' ', false, json::error_handler_t::replace) << std::endl;
        }
    }
    mtmd_bitmap_free(v.cloned);
    mtmd_helper_gen_audio_free(v.gen);
    mtmd_free(v.mctx);
    llama_free(v.lctx);
    llama_model_free(model);
    return 0;
}
