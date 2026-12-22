// Recognition that does not start over at each step, with Qwen3-ASR over
// llama.cpp (docs/design/translator.md, Recognition). A program for the
// benchmark: one JSON request a line in, one answer a line out
// (src/engines/process.rs, recognise).
//
// The encoder hears audio in windows that do not see each other. A finished
// window is encoded once and stays in the language model's cache; only the
// open one is heard again. The last transcript is given as a draft and
// checked in one batch, which changes no word (proofs/model/Translate).
//
//   asr MODEL.gguf MMPROJ.gguf [--threads 4] [--gpu-layers 0] [--window 8] [--plain]
//
// --window: seconds. 8 is the model's own; a shorter one is quicker, and may
// hear worse. --plain: start over each step, to compare.
#include "llama.h"
#include "mtmd.h"
#include "nlohmann/json.hpp"

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <stdexcept>
#include <string>
#include <vector>

#pragma GCC diagnostic ignored "-Wdeprecated-declarations" // llama_batch_init, llama_decode

using json = nlohmann::json;
using tokens = std::vector<llama_token>;

static constexpr int RATE = 16000;
static constexpr int BATCH = 512;
static constexpr int CONTEXT = 2048;

static double now_ms() {
    return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now().time_since_epoch()).count();
}

static std::vector<float> samples(const std::string & b64) {
    std::string bytes;
    uint32_t bits = 0;
    int have = 0;
    for (char c : b64) {
        int v = c >= 'A' && c <= 'Z' ? c - 'A' : c >= 'a' && c <= 'z' ? c - 'a' + 26 : c >= '0' && c <= '9' ? c - '0' + 52 : c == '+' ? 62 : c == '/' ? 63 : -1;
        if (c == '=') break;
        if (v < 0) throw std::runtime_error("the audio is not base64");
        bits = bits << 6 | (uint32_t) v;
        if ((have += 6) >= 8) bytes.push_back((char) (bits >> (have -= 8) & 0xFF));
    }
    std::vector<float> out(bytes.size() / 2);
    for (size_t i = 0; i < out.size(); i++)
        out[i] = (int16_t) ((uint8_t) bytes[2 * i] | (uint8_t) bytes[2 * i + 1] << 8) / 32768.0f;
    return out;
}

struct Engine {
    llama_context * ctx;
    mtmd_context * ears;
    const llama_vocab * vocab;
    llama_batch words, sounds;
    int n_vocab, n_embd;
    llama_pos at = 0; // how much the cache holds

    tokens cut(const std::string & s) {
        tokens out(s.size() + 8);
        int n = llama_tokenize(vocab, s.data(), (int) s.size(), out.data(), (int) out.size(), false, true);
        out.resize(std::max(n, 0));
        return out;
    }

    void back_to(llama_pos p) {
        llama_memory_seq_rm(llama_get_memory(ctx), 0, p, -1);
        at = p;
    }

    void run(llama_batch & b, int n, int first) {
        b.n_tokens = n;
        for (int i = 0; i < n; i++) {
            b.pos[i] = at + i;
            b.n_seq_id[i] = 1;
            b.seq_id[i][0] = 0;
            b.logits[i] = i >= first;
            // this model wants four places for a sound, all alike
            for (int d = 1; b.embd && d < 4; d++) b.pos[d * n + i] = at + i;
        }
        if (at + n > CONTEXT || llama_decode(ctx, b) != 0) throw std::runtime_error("the model could not go on");
        at += n;
    }

    // the model's choice after each token from index `first` on
    tokens read(const tokens & t, int first) {
        if ((int) t.size() > BATCH) throw std::runtime_error("too many words at once");
        std::copy(t.begin(), t.end(), words.token);
        run(words, (int) t.size(), first);
        tokens out;
        for (int i = first; i < (int) t.size(); i++) {
            const float * l = llama_get_logits_ith(ctx, i);
            out.push_back((llama_token) (std::max_element(l, l + n_vocab) - l));
        }
        return out;
    }

    void hear(const float * pcm, size_t n) {
        mtmd_bitmap * sound = mtmd_bitmap_init_from_audio(n, pcm);
        mtmd_input_chunks * parts = mtmd_input_chunks_init();
        mtmd_input_text text = {};
        text.text = mtmd_get_marker(ears);
        text.text_len = strlen(text.text);
        text.parse_special = true;
        const mtmd_bitmap * all[] = {sound};
        bool ok = mtmd_tokenize(ears, parts, &text, all, 1) == 0;
        for (size_t i = 0; ok && i < mtmd_input_chunks_size(parts); i++) {
            const mtmd_input_chunk * c = mtmd_input_chunks_get(parts, i);
            if (mtmd_input_chunk_get_type(c) != MTMD_INPUT_CHUNK_TYPE_AUDIO) continue; // the marks are ours, once
            ok = mtmd_encode_chunk(ears, c) == 0;
            size_t rows = mtmd_input_chunk_get_n_tokens(c);
            const float * e = ok ? mtmd_get_output_embd(ears) : nullptr;
            for (size_t r = 0; ok && r < rows; r += BATCH) {
                int m = (int) std::min<size_t>(BATCH, rows - r);
                memcpy(sounds.embd, e + r * n_embd, sizeof(float) * n_embd * m);
                run(sounds, m, m);
            }
        }
        mtmd_input_chunks_free(parts);
        mtmd_bitmap_free(sound);
        if (!ok) throw std::runtime_error("the sound could not be heard");
    }
};

int main(int argc, char ** argv) {
    int threads = 4, gpu = 0, window = 8;
    bool plain = false;
    for (int i = 3; i < argc; i++) {
        if (!strcmp(argv[i], "--plain")) plain = true;
        else if (!strcmp(argv[i], "--threads") && i + 1 < argc) threads = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--gpu-layers") && i + 1 < argc) gpu = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--window") && i + 1 < argc) window = std::max(1, atoi(argv[++i]));
    }
    auto quiet = [](ggml_log_level, const char *, void *) {};
    llama_log_set(quiet, nullptr);
    mtmd_log_set(quiet, nullptr);
    ggml_backend_load_all();
    auto mp = llama_model_default_params();
    mp.n_gpu_layers = gpu;
    llama_model * model = argc > 2 ? llama_model_load_from_file(argv[1], mp) : nullptr;
    if (!model) { fprintf(stderr, "asr: no model\n"); return 1; }
    auto cp = llama_context_default_params();
    cp.n_ctx = CONTEXT;
    cp.n_batch = cp.n_ubatch = BATCH;
    cp.n_threads = cp.n_threads_batch = threads;
    auto ep = mtmd_context_params_default();
    ep.use_gpu = gpu > 0;
    ep.n_threads = threads;
    ep.print_timings = false;
    Engine e;
    e.ctx = llama_init_from_model(model, cp);
    e.ears = mtmd_init_from_file(argv[2], model, ep);
    if (!e.ctx || !e.ears) { fprintf(stderr, "asr: could not start\n"); return 1; }
    e.vocab = llama_model_get_vocab(model);
    e.n_vocab = llama_vocab_n_tokens(e.vocab);
    e.n_embd = llama_model_n_embd_inp(model);
    e.words = llama_batch_init(BATCH, 0, 1);
    e.sounds = llama_batch_init(BATCH, e.n_embd, 1);
    llama_pos * places = (llama_pos *) realloc(e.sounds.pos, sizeof(llama_pos) * 4 * BATCH);
    if (!places || !mtmd_decode_use_mrope(e.ears)) { fprintf(stderr, "asr: not a model this knows\n"); return 1; }
    e.sounds.pos = places;

    const tokens head = e.cut("<|im_start|>system\n<|im_end|>\n<|im_start|>user\n<|audio_start|>");
    const tokens tail = e.cut("<|audio_end|><|im_end|>\n<|im_start|>assistant\n");

    e.read(head, (int) head.size()); // so the first request is not slower
    std::cout << json{{"ready", true}}.dump() << std::endl;

    int64_t segment = -1;
    std::vector<float> pcm;
    size_t kept = 0;       // samples in finished windows
    llama_pos kept_at = 0; // and the cache's end after them
    tokens before;
    std::string line;
    while (std::getline(std::cin, line)) {
        try {
            json q = json::parse(line);
            const double t0 = now_ms();
            if (q.at("segment") != segment || plain) {
                if (q.at("segment") != segment) {
                    std::fill(pcm.begin(), pcm.end(), 0.0f);
                    pcm.clear();
                    segment = q.at("segment");
                }
                kept = 0;
                before.clear();
                e.back_to(0);
                e.read(head, (int) head.size());
                kept_at = e.at;
            }
            if (q.at("from").get<size_t>() != pcm.size()) throw std::runtime_error("some audio is missing");
            for (float s : samples(q.at("pcm"))) pcm.push_back(s);
            e.back_to(kept_at);
            const size_t w = (size_t) window * RATE;
            while (pcm.size() - kept >= w) {
                e.hear(pcm.data() + kept, w);
                kept += w;
                kept_at = e.at;
            }
            if (pcm.size() > kept) e.hear(pcm.data() + kept, pcm.size() - kept);
            const double t1 = now_ms();

            tokens ask = tail;
            ask.insert(ask.end(), before.begin(), before.end());
            tokens choices = e.read(ask, (int) tail.size() - 1);
            tokens said;
            size_t ok = 0;
            while (ok < before.size() && choices[ok] == before[ok]) said.push_back(before[ok++]);
            e.back_to(e.at - (llama_pos) (before.size() - ok));
            llama_token next = choices[ok];
            // no one says more than about ten tokens a second
            const size_t most = 32 + pcm.size() / 1600;
            while (!llama_vocab_is_eog(e.vocab, next) && said.size() < most) {
                said.push_back(next);
                next = e.read({next}, 0).back();
            }
            before = said;
            std::string text;
            for (llama_token t : said) {
                char buf[256];
                int n = llama_token_to_piece(e.vocab, t, buf, sizeof buf, 0, true);
                text.append(buf, std::max(n, 0));
            }
            json a = {{"checked", ok}, {"made", said.size() - ok}, {"hear_ms", t1 - t0}, {"read_ms", now_ms() - t1}};
            const std::string mark = "<asr_text>";
            size_t m = text.find(mark);
            if (m != std::string::npos) {
                std::string lang = text.substr(0, m);
                if (lang == "language English") a["lang"] = "en";
                if (lang == "language Chinese") a["lang"] = "zh";
                text = text.substr(m + mark.size());
            }
            a["text"] = text;
            std::cout << a.dump(-1, ' ', false, json::error_handler_t::replace) << std::endl;
        } catch (const std::exception & x) {
            segment = -1;
            std::cout << json{{"error", x.what()}}.dump() << std::endl;
        }
    }
    llama_batch_free(e.words);
    llama_batch_free(e.sounds);
    mtmd_free(e.ears);
    llama_free(e.ctx);
    llama_model_free(model);
    return 0;
}
