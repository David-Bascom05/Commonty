// Commonty's thin C layer over llama.cpp's audio input (mtmd): Qwen3-ASR, a speech recogniser that is a small
// language model fed the sound's encoding. Flat arguments only; the answer is greedy and the same every time.
#include "shim_log.h"
#include "llama.h"
#include "mtmd.h"
#include "shim_dev.h"
#include <algorithm>
#include <cstdlib>
#include <cstdio>
#include <cstring>
#include <new>
#include <string>
#include <vector>

extern "C" {

struct ce_asr {
    llama_model * model;
    llama_context * ctx;
    mtmd_context * mm;
    llama_sampler * smpl;
    const llama_vocab * vocab;
    int n_batch;
};

int ce_asr_run(ce_asr * a, const float * pcm, int n, const char * context, const char * language, int max_new, char * out, int cap, char * lang_out, int lang_cap, char * why, size_t room);

// Reads the prompt into the model: its words, and in the marker's place the sound, encoded. (llama.cpp has this in
// mtmd-helper.cpp, which also opens sound and picture files and brings two libraries for that: ours are samples already.)
static int read_in(ce_asr * a, const mtmd_input_chunks * chunks) {
    llama_pos past = 0;
    const size_t count = mtmd_input_chunks_size(chunks);
    for (size_t c = 0; c < count; c++) {
        const mtmd_input_chunk * chunk = mtmd_input_chunks_get(chunks, c);
        const auto type = mtmd_input_chunk_get_type(chunk);
        const llama_token * words = nullptr;
        float * sound = nullptr;
        size_t n = 0;
        // a model with positions of more than one part (time, height, width) is given each sound position in all of them
        int parts = 1;
        if (type == MTMD_INPUT_CHUNK_TYPE_TEXT) {
            words = mtmd_input_chunk_get_tokens_text(chunk, &n);
        } else if (type == MTMD_INPUT_CHUNK_TYPE_AUDIO) {
            if (mtmd_encode_chunk(a->mm, chunk) != 0) return -1;
            sound = mtmd_get_output_embd(a->mm);
            n = mtmd_input_chunk_get_n_tokens(chunk);
            if (mtmd_decode_use_mrope(a->mm)) parts = 4;
        } else {
            return -1;
        }
        const size_t width = sound ? llama_model_n_embd_inp(a->model) : 0;
        for (size_t at = 0; at < n; at += a->n_batch) {
            const int k = (int) std::min<size_t>(a->n_batch, n - at);
            std::vector<llama_pos> pos((size_t) k * parts);
            for (int p = 0; p < parts; p++) {
                for (int i = 0; i < k; i++) pos[(size_t) p * k + i] = past + i;
            }
            llama_seq_id zero = 0;
            std::vector<int32_t> of(k, 1);
            std::vector<llama_seq_id *> seq((size_t) k + 1, &zero);
            seq[k] = nullptr;
            std::vector<int8_t> told(k, 0);
            told[k - 1] = c + 1 == count && at + k == n;
            llama_batch b{k, words ? const_cast<llama_token *>(words + at) : nullptr, sound ? sound + at * width : nullptr,
                pos.data(), of.data(), seq.data(), told.data()};
            if (llama_decode(a->ctx, b) != 0) return -1;
            past += k;
        }
    }
    return 0;
}

static void say(char * why, size_t room, const char * what) {
    if (why && room) std::snprintf(why, room, "%s", what);
}

static bool g_asr_backends = false;

// where the audio part runs is told to llama.cpp by this name in the environment; none: where it likes
static void set_device(const char * name) {
#if defined(_WIN32)
    _putenv_s("MTMD_BACKEND_DEVICE", name ? name : "");
#else
    if (name) setenv("MTMD_BACKEND_DEVICE", name, 1); else unsetenv("MTMD_BACKEND_DEVICE");
#endif
}

// `use_gpu`: the model's layers and the audio encoder go to the best device ggml finds (when this build has one); the
// caller opens again with 0 if that fails. `why` says what failed.
ce_asr * ce_asr_open(const char * model_path, const char * mmproj_path, int use_gpu, int threads, char * why, size_t room) {
    ce_quiet();
    if (!g_asr_backends) { llama_backend_init(); g_asr_backends = true; }
    llama_model_params mp = llama_model_default_params();
    // the strongest graphics device alone (the model and its audio part both on it), or the processor
    ggml_backend_dev_t gpu = use_gpu ? ce_pick_gpu(nullptr, nullptr) : nullptr;
    ggml_backend_dev_t only[2] = {gpu, nullptr};
    if (gpu) {
        mp.devices = only;
        mp.n_gpu_layers = 999;
        mp.main_gpu = 0;
        set_device(ggml_backend_dev_name(gpu));
    } else {
        mp.n_gpu_layers = 0;
        set_device(nullptr);
    }
    use_gpu = gpu != nullptr;
    mp.use_mmap = true;
    llama_model * m = llama_model_load_from_file(model_path, mp);
    if (!m) { say(why, room, "the speech model could not be loaded"); return nullptr; }
    llama_context_params cp = llama_context_default_params();
    // a window of speech is at most half a minute: about four hundred positions, with the prompt and the answer
    cp.n_ctx = 4096;
    cp.n_batch = 2048;
    cp.n_ubatch = 2048;
    cp.n_threads = threads > 0 ? threads : 4;
    cp.n_threads_batch = cp.n_threads;
    llama_context * c = llama_init_from_model(m, cp);
    if (!c) { llama_model_free(m); say(why, room, "the speech model has no room to run"); return nullptr; }
    mtmd_context_params xp = mtmd_context_params_default();
    xp.use_gpu = use_gpu != 0;
    xp.n_threads = cp.n_threads;
    xp.print_timings = false;
    xp.warmup = true; // the first encode is done now, where the graphs and the shaders are made, not at the first dictation
    mtmd_context * mm = mtmd_init_from_file(mmproj_path, m, xp);
    if (!mm) { llama_free(c); llama_model_free(m); say(why, room, "the speech model's audio part could not be loaded"); return nullptr; }
    if (!mtmd_support_audio(mm)) { mtmd_free(mm); llama_free(c); llama_model_free(m); say(why, room, "this model does not take sound"); return nullptr; }
    llama_sampler * s = llama_sampler_chain_init(llama_sampler_chain_default_params());
    llama_sampler_chain_add(s, llama_sampler_init_greedy());
    ce_asr * a = new (std::nothrow) ce_asr{m, c, mm, s, llama_model_get_vocab(m), (int) cp.n_batch};
    if (!a) { llama_sampler_free(s); mtmd_free(mm); llama_free(c); llama_model_free(m); return nullptr; }
    if (use_gpu) {
        // the graphics card makes its programs the first time it is asked (seconds, once; the driver keeps them after): ask now, with a second of
        // quiet, so that the first dictation is not the one that waits. Its answer is nothing.
        std::vector<float> quiet(16000, 0.0f);
        char sink[256], lang[32];
        ce_asr_run(a, quiet.data(), (int) quiet.size(), "", "", 6, sink, sizeof sink, lang, sizeof lang, nullptr, 0);
    }
    return a;
}

void ce_asr_close(ce_asr * a) {
    if (!a) return;
    llama_sampler_free(a->smpl);
    mtmd_free(a->mm);
    llama_free(a->ctx);
    llama_model_free(a->model);
    delete a;
}

// Recognises `n` 16 kHz samples. `context` (may be empty): words to expect, which the model takes in its system text.
// `language` (may be empty): the language's name ("English"), which skips its guessing. Writes the transcript, NUL ended,
// to `out`; returns its length, or -1 (and `why`).
int ce_asr_run(ce_asr * a, const float * pcm, int n, const char * context, const char * language, int max_new, char * out, int cap, char * lang_out, int lang_cap, char * why, size_t room) {
    if (!a || !pcm || n <= 0 || !out || cap <= 0) return -1;
    std::string prompt = "<|im_start|>system\n";
    if (context && *context) prompt += context;
    prompt += "<|im_end|>\n<|im_start|>user\n";
    prompt += mtmd_default_marker();
    prompt += "<|im_end|>\n<|im_start|>assistant\n";
    if (language && *language) { prompt += "language "; prompt += language; prompt += "<asr_text>"; }
    mtmd_bitmap * bmp = mtmd_bitmap_init_from_audio((size_t) n, pcm);
    if (!bmp) { say(why, room, "the sound could not be taken"); return -1; }
    mtmd_input_chunks * chunks = mtmd_input_chunks_init();
    mtmd_input_text text{prompt.c_str(), prompt.size(), /*add_special=*/false, /*parse_special=*/true};
    const mtmd_bitmap * bitmaps[1] = {bmp};
    int rc = mtmd_tokenize(a->mm, chunks, &text, bitmaps, 1);
    mtmd_bitmap_free(bmp);
    if (rc != 0) { mtmd_input_chunks_free(chunks); say(why, room, "the sound could not be prepared"); return -1; }
    llama_memory_clear(llama_get_memory(a->ctx), true);
    llama_sampler_reset(a->smpl);
    rc = read_in(a, chunks);
    mtmd_input_chunks_free(chunks);
    if (rc != 0) { say(why, room, "the sound could not be run through the model"); return -1; }
    std::string raw;
    for (int i = 0; i < max_new; i++) {
        llama_token t = llama_sampler_sample(a->smpl, a->ctx, -1);
        if (llama_vocab_is_eog(a->vocab, t)) break;
        char piece[256];
        int k = llama_token_to_piece(a->vocab, t, piece, sizeof piece, 0, /*special=*/true);
        if (k < 0) { say(why, room, "a word of the answer is too long"); return -1; }
        raw.append(piece, k);
        llama_batch b = llama_batch_get_one(&t, 1);
        if (llama_decode(a->ctx, b) != 0) { say(why, room, "the answer broke off"); return -1; }
    }
    // "language English<asr_text>the words": the words are after the tag (or, with the language given, are all there is)
    const std::string tag = "<asr_text>";
    size_t at = raw.find(tag);
    // the language it said (or was told): "language English" before the tag
    if (lang_out && lang_cap > 0) {
        std::string l = language && *language ? language : "";
        if (at != std::string::npos && raw.rfind("language ", 0) == 0) l = raw.substr(9, at - 9);
        int k = (int) l.size() < lang_cap - 1 ? (int) l.size() : lang_cap - 1;
        std::memcpy(lang_out, l.data(), k);
        lang_out[k] = 0;
    }
    std::string words = at == std::string::npos ? raw : raw.substr(at + tag.size());
    // a model that says only its language (silence) has said no words
    if (at == std::string::npos && words.rfind("language", 0) == 0) words.clear();
    // the end-of-text marks a model may write out
    for (const char * mark : {"<|im_end|>", "<|endoftext|>"}) {
        size_t m = words.find(mark);
        if (m != std::string::npos) words.erase(m);
    }
    int w = (int) words.size() < cap - 1 ? (int) words.size() : cap - 1;
    std::memcpy(out, words.data(), w);
    out[w] = 0;
    return w;
}

}
