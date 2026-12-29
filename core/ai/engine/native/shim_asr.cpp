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

// The encoder gives this many positions for a second of sound
static const int POSITIONS = 13;

struct ce_asr {
    llama_model * model;
    llama_context * ctx;
    mtmd_context * mm;
    const llama_vocab * vocab;
    int n_batch;
    llama_pos begun;                  // the words before the sound: positions in the model
    llama_pos kept;                   // the same and the sound that stays
    llama_pos past;                   // the same and the recording's end so far
    std::vector<llama_token> written; // the last writing
    bool anew;                        // the sound begins elsewhere than at the last writing
    const int * hurry;                // while a call that can be given up runs: set by another thread when it is no longer wanted
    int parts;                        // how many parts of the encoding were looked at
};

static bool told(const int * hurry) { return hurry && *(const volatile int *) hurry; }

// Asked by the engine between two steps of its computation: whether to stop it
static bool stops(void * a) { return told(((const ce_asr *) a)->hurry); }

// The same for the encoder, which asks before each step whether it is to stop after it (now and then: each time costs a little),
// and then whether to go on
static bool goes_on(struct ggml_tensor *, bool ask, void * data) {
    ce_asr * a = (ce_asr *) data;
    return ask ? a->hurry && ++a->parts % 32 == 0 : !told(a->hurry);
}

int ce_asr_begin(ce_asr * a, const char * context);
int ce_asr_hear(ce_asr * a, const float * pcm, int n, int skip, int keep, const int * hurry);
int ce_asr_write(ce_asr * a, const char * language, int max_new, const int * hurry, char * out, int cap, char * lang_out, int lang_cap);
void ce_asr_forget(ce_asr * a);

// Reads `n` words of the prompt, or as many positions of encoded sound, into the model after `past`. `told` is how many of the
// last ones the model says its next word for. Returns 0, or what the model answered.
static int read_in(ce_asr * a, const llama_token * words, const float * sound, size_t n, size_t told, llama_pos past) {
    // a model with positions of more than one part (time, height, width) is given each sound position in all of them
    const int parts = sound && mtmd_decode_use_mrope(a->mm) ? 4 : 1;
    const size_t width = sound ? llama_model_n_embd_inp(a->model) : 0;
    for (size_t at = 0; at < n; at += a->n_batch) {
        const int k = (int) std::min<size_t>(a->n_batch, n - at);
        std::vector<llama_pos> pos((size_t) k * parts);
        for (int p = 0; p < parts; p++) {
            for (int i = 0; i < k; i++) pos[(size_t) p * k + i] = past + (llama_pos) at + i;
        }
        llama_seq_id zero = 0;
        std::vector<int32_t> of(k, 1);
        std::vector<llama_seq_id *> seq((size_t) k + 1, &zero);
        seq[k] = nullptr;
        std::vector<int8_t> tell(k, 0);
        for (int i = 0; i < k; i++) tell[i] = at + i + told >= n;
        llama_batch b{k, words ? const_cast<llama_token *>(words + at) : nullptr, sound ? const_cast<float *>(sound) + at * width : nullptr,
            pos.data(), of.data(), seq.data(), tell.data()};
        // 2: `stops` said so
        const int rc = llama_decode(a->ctx, b);
        if (rc != 0) return rc;
    }
    return 0;
}

static std::vector<llama_token> tokens_of(ce_asr * a, const std::string & text) {
    std::vector<llama_token> t(text.size() + 8);
    const int n = llama_tokenize(a->vocab, text.data(), (int) text.size(), t.data(), (int) t.size(), /*add_special=*/false, /*parse_special=*/true);
    t.resize(n > 0 ? n : 0);
    return t;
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
    // (with no device named, llama.cpp would take a card's memory and give it work even with no layer on it)
    mp.devices = only;
    mp.n_gpu_layers = gpu ? 999 : 0;
    set_device(gpu ? ggml_backend_dev_name(gpu) : nullptr);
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
    ce_asr * a = new (std::nothrow) ce_asr{};
    if (!a) { llama_model_free(m); return nullptr; }
    cp.abort_callback = stops;
    cp.abort_callback_data = a;
    llama_context * c = llama_init_from_model(m, cp);
    if (!c) { delete a; llama_model_free(m); say(why, room, "the speech model has no room to run"); return nullptr; }
    mtmd_context_params xp = mtmd_context_params_default();
    xp.use_gpu = use_gpu != 0;
    xp.n_threads = cp.n_threads;
    xp.print_timings = false;
    xp.warmup = true; // the first encode is done now, where the graphs and the shaders are made, not at the first dictation
    xp.cb_eval = goes_on;
    xp.cb_eval_user_data = a;
    mtmd_context * mm = mtmd_init_from_file(mmproj_path, m, xp);
    if (!mm) { delete a; llama_free(c); llama_model_free(m); say(why, room, "the speech model's audio part could not be loaded"); return nullptr; }
    if (!mtmd_support_audio(mm)) { delete a; mtmd_free(mm); llama_free(c); llama_model_free(m); say(why, room, "this model does not take sound"); return nullptr; }
    a->model = m;
    a->ctx = c;
    a->mm = mm;
    a->vocab = llama_model_get_vocab(m);
    a->n_batch = (int) cp.n_batch;
    if (use_gpu) {
        // the graphics card makes its programs the first time it is asked (seconds, once; the driver keeps them after): ask now, with a second of
        // quiet, so that the first dictation is not the one that waits. Its answer is nothing.
        std::vector<float> quiet(16000, 0.0f);
        char sink[256], lang[32];
        ce_asr_begin(a, "");
        ce_asr_hear(a, quiet.data(), (int) quiet.size(), 0, 0, nullptr);
        ce_asr_write(a, "", 6, nullptr, sink, sizeof sink, lang, sizeof lang);
        ce_asr_forget(a);
    }
    return a;
}

void ce_asr_close(ce_asr * a) {
    if (!a) return;
    mtmd_free(a->mm);
    llama_free(a->ctx);
    llama_model_free(a->model);
    delete a;
}

// The model listens in steps, so that what is said is taken in while the person goes on speaking: `ce_asr_begin` reads the words
// before the sound, `ce_asr_hear` encodes a stretch and adds it to what was heard, `ce_asr_write` writes down all that was heard.
// What was heard stays, and more can be added after each writing.

// Forgets the last recording: its sound and its words, zeroed.
void ce_asr_forget(ce_asr * a) {
    if (!a) return;
    llama_memory_clear(llama_get_memory(a->ctx), true);
    a->past = a->kept = a->begun = 0;
    a->written.clear();
}

// `context` (may be empty): words to expect, which the model takes in its system text.
int ce_asr_begin(ce_asr * a, const char * context) {
    if (!a) return -1;
    // what is behind the last position is not read; zeroing it takes a tenth of a second, and is for the recording's end
    llama_memory_clear(llama_get_memory(a->ctx), false);
    a->anew = true;
    const auto words = tokens_of(a, std::string("<|im_start|>system\n") + (context ? context : "") + "<|im_end|>\n<|im_start|>user\n<|audio_start|>");
    if (words.empty() || read_in(a, words.data(), nullptr, words.size(), 0, 0) != 0) { ce_asr_forget(a); return -1; }
    a->past = a->kept = a->begun = (llama_pos) words.size();
    return 0;
}

// Goes back to the first `seconds` of what was heard.
void ce_asr_back(ce_asr * a, int seconds) {
    if (!a) return;
    a->past = a->kept = std::min(a->kept, a->begun + seconds * POSITIONS);
    llama_memory_seq_rm(llama_get_memory(a->ctx), 0, a->kept, -1);
}

// Adds `n` 16 kHz samples (at most eight seconds, what the encoder looks at together) to what was heard. The first `skip` of them
// were heard before and only tell the encoder what came before; the next ones up to `keep` stay (both whole seconds), and what
// comes after `keep` is the recording's end so far, whose place the next stretch takes. `hurry` as for `ce_asr_write`: given up,
// nothing of the stretch was added.
int ce_asr_hear(ce_asr * a, const float * pcm, int n, int skip, int keep, const int * hurry) {
    const int second = 16000;
    if (!a || !pcm || a->kept <= 0 || skip < 0 || n <= skip || n > 8 * second || keep < skip || keep > n || skip % second || keep % second) return -1;
    if (a->past != a->kept) { llama_memory_seq_rm(llama_get_memory(a->ctx), 0, a->kept, -1); a->past = a->kept; }
    // a frame is made for each 10 ms and one more: without the last sample, whole seconds make whole seconds of frames
    mtmd_bitmap * bmp = mtmd_bitmap_init_from_audio((size_t) (n % second == 0 ? n - 1 : n), pcm);
    if (!bmp) return -1;
    mtmd_input_chunks * chunks = mtmd_input_chunks_init();
    mtmd_input_text text{mtmd_default_marker(), std::strlen(mtmd_default_marker()), /*add_special=*/false, /*parse_special=*/true};
    const mtmd_bitmap * bitmaps[1] = {bmp};
    int rc = mtmd_tokenize(a->mm, chunks, &text, bitmaps, 1);
    mtmd_bitmap_free(bmp);
    a->hurry = hurry;
    const size_t width = llama_model_n_embd_inp(a->model), first = (size_t) (skip / second) * POSITIONS;
    int sounds = 0;
    for (size_t c = 0; rc == 0 && c < mtmd_input_chunks_size(chunks); c++) {
        const mtmd_input_chunk * chunk = mtmd_input_chunks_get(chunks, c);
        if (mtmd_input_chunk_get_type(chunk) != MTMD_INPUT_CHUNK_TYPE_AUDIO) continue;
        const size_t end = mtmd_input_chunk_get_n_tokens(chunk);
        if (told(hurry)) { rc = -2; break; }
        if (sounds++ > 0 || end <= first || mtmd_encode_chunk(a->mm, chunk) != 0) { rc = -1; break; }
        if (told(hurry)) { rc = -2; break; }
        rc = read_in(a, nullptr, mtmd_get_output_embd(a->mm) + first * width, end - first, 0, a->past);
        if (rc != 0) {
            if (told(hurry)) rc = -2;
            llama_memory_seq_rm(llama_get_memory(a->ctx), 0, a->past, -1);
            break;
        }
        a->past += (llama_pos) (end - first);
    }
    a->hurry = nullptr;
    mtmd_input_chunks_free(chunks);
    if (rc == -2) return rc;
    if (rc != 0 || sounds != 1) return -1;
    a->kept += (keep - skip) / second * POSITIONS;
    return 0;
}

static llama_token likeliest(ce_asr * a, int at) {
    const float * l = llama_get_logits_ith(a->ctx, at);
    return l ? (llama_token) (std::max_element(l, l + llama_vocab_n_tokens(a->vocab)) - l) : LLAMA_TOKEN_NULL;
}

// Writes down what was heard, the likeliest word each time. `language` (may be empty): the language's name ("English"), which skips
// its guessing. The last writing is held up to the model as a guess of this one: it reads many words at once much faster than it
// writes them one by one, and says of each whether it would have written it, so a wrong guess costs time and never a word.
// `hurry` (may be null): when it is not 0, the writing is given up. Writes the transcript, NUL ended, to `out`; returns its length,
// -1 (it failed) or -2 (given up).
int ce_asr_write(ce_asr * a, const char * language, int max_new, const int * hurry, char * out, int cap, char * lang_out, int lang_cap) {
    if (!a || a->past <= 0 || !out || cap <= 0) return -1;
    std::string after = "<|audio_end|><|im_end|>\n<|im_start|>assistant\n";
    if (language && *language) { after += "language "; after += language; after += "<asr_text>"; }
    std::vector<llama_token> batch = tokens_of(a, after), answer, guess;
    std::swap(guess, a->written);
    llama_memory_t mem = llama_get_memory(a->ctx);
    llama_pos past = a->past;
    size_t held = 0;   // how much of the guess is behind us
    // how much of it is held up now; of one that began elsewhere, only the language
    size_t ahead = a->anew ? 3 : guess.size();
    a->anew = false;
    a->hurry = hurry;
    int state = 0;
    while (true) {
        if (told(hurry)) { state = -2; break; }
        ahead = std::min(ahead, guess.size() - held);
        batch.insert(batch.end(), guess.begin() + held, guess.begin() + held + ahead);
        if ((size_t) past + batch.size() >= llama_n_ctx(a->ctx) || batch.size() > (size_t) a->n_batch) { state = -1; break; }
        if (read_in(a, batch.data(), nullptr, batch.size(), ahead + 1, past) != 0) { state = told(hurry) ? -2 : -1; break; }
        const size_t before = batch.size() - ahead;
        size_t right = 0;
        llama_token next = likeliest(a, (int) before - 1);
        while (right < ahead && next == guess[held + right]) {
            answer.push_back(next);
            right++;
            next = likeliest(a, (int) (before + right) - 1);
        }
        held += right;
        past += (llama_pos) (before + right);
        if (right < ahead) llama_memory_seq_rm(mem, 0, past, -1);
        if (next == LLAMA_TOKEN_NULL) { state = -1; break; }
        if (llama_vocab_is_eog(a->vocab, next) || (int) answer.size() >= max_new) break;
        answer.push_back(next);
        batch.assign(1, next);
        // a word that differs from the guess: if the guess says it a little later, or it and the word before it anywhere later, it is
        // right again from there
        ahead = 0;
        const llama_token before_it = answer.size() > 1 ? answer[answer.size() - 2] : LLAMA_TOKEN_NULL;
        for (size_t j = held; j < guess.size(); j++) {
            if (guess[j] == next && (j < held + 4 || guess[j - 1] == before_it)) { held = j + 1; ahead = 16; break; }
        }
    }
    a->hurry = nullptr;
    llama_memory_seq_rm(mem, 0, a->past, -1);
    if (state != 0) {
        // given up: what was written and what was still held up to it are the next one's guess
        answer.insert(answer.end(), guess.begin() + held, guess.end());
        a->written = std::move(answer);
        return state;
    }
    std::string raw;
    for (llama_token t : answer) {
        char piece[256];
        const int k = llama_token_to_piece(a->vocab, t, piece, sizeof piece, 0, /*special=*/true);
        if (k < 0) return -1;
        raw.append(piece, k);
    }
    a->written = std::move(answer);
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
