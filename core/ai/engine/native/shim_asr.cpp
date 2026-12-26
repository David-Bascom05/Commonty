// Commonty's thin C layer over llama.cpp's audio input (mtmd): Qwen3-ASR, a speech recogniser that is a small
// language model fed the sound's encoding. Flat arguments only; the answer is greedy and the same every time.
#include "shim_log.h"
#include "llama.h"
#include "mtmd.h"
#include "shim_dev.h"
#include <algorithm>
#include <atomic>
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
    const llama_vocab * vocab;
    int n_batch;
    const std::atomic<unsigned char> * stop;
    // what the last recording left, for the next that begins with it (`more`): its prompt's first words, the samples of its whole blocks,
    // where in the model's memory each of those ends, and the first words do (0: not read), and the words written
    std::string context;
    std::vector<float> kept;
    std::vector<llama_pos> ends;
    llama_pos head;
    std::vector<llama_token> guess;
    // where the words after the sound are in the model's memory (in the sequence WORDS): from `at`, the prompt's last ones and then the
    // first `held` of `guess`; and how many samples they were written for
    llama_pos at;
    int held;
    size_t heard;
    // they were told to move, which llama.cpp does at the start of the next batch: cut short in the middle, they would be spoilt
    bool moving;
};

// The model's memory is of two sequences: what is read and written now, and between two calls the words written, which are moved along
// when more sound comes before them
static const llama_seq_id NOW = 0, WORDS = 1;

// a block of sound, as the encoder takes it (mtmd-audio.cpp, window_size; patches/llama.cpp-sound-in-blocks-of-two-seconds.patch)
static const size_t BLOCK = 2 * 16000;
// and its last frames look at this many samples after it
static const size_t AFTER = 200;

int ce_asr_run(ce_asr * a, const float * pcm, int n, const char * context, const char * language, int more, int max_new, char * out, int cap, char * lang_out, int lang_cap, char * why, size_t room);

// Set by another thread to end what runs now (nothing set: 0). Looked at between the parts of the work, some milliseconds apart.
static bool told_to_stop(const ce_asr * a) {
    return a->stop && a->stop->load(std::memory_order_relaxed) != 0;
}

// asked by ggml in the middle of a computation of the language model
static bool stop_words(void * a) {
    return !((const ce_asr *) a)->moving && told_to_stop((const ce_asr *) a);
}

// the same for the sound's encoder: ggml asks before each step whether it is to come back after it, and goes on if told so
static bool stop_sound(ggml_tensor * t, bool ask, void * a) {
    if (ask) return t->op == GGML_OP_MUL_MAT || t->op == GGML_OP_CONV_2D;
    return !told_to_stop((const ce_asr *) a);
}

// One batch at position `past`: words or sound, with what the model says after each of the last `told` of them.
static int step(ce_asr * a, const llama_token * words, float * sound, int k, llama_pos past, int parts, int told) {
    std::vector<llama_pos> pos((size_t) k * parts);
    for (int p = 0; p < parts; p++) {
        for (int i = 0; i < k; i++) pos[(size_t) p * k + i] = past + i;
    }
    llama_seq_id zero = 0;
    std::vector<int32_t> of(k, 1);
    std::vector<llama_seq_id *> seq((size_t) k + 1, &zero);
    seq[k] = nullptr;
    std::vector<int8_t> tell(k, 0);
    for (int i = std::max(0, k - told); i < k; i++) tell[i] = 1;
    llama_batch b{k, const_cast<llama_token *>(words), sound, pos.data(), of.data(), seq.data(), tell.data()};
    const int rc = llama_decode(a->ctx, b);
    a->moving = false;
    return rc;
}

// What is kept of the sound read last is let go of: the samples zeroed, and the model's memory of them too.
static void forget(ce_asr * a) {
    std::fill(a->kept.begin(), a->kept.end(), 0.0f);
    a->kept.clear();
    a->ends.clear();
    a->head = 0;
    a->guess.clear();
    a->held = 0;
    a->heard = 0;
    a->moving = false;
    llama_memory_clear(llama_get_memory(a->ctx), true);
}

// Lets go of what was kept from the first sample that is another than `pcm`'s: the blocks before it stay. True: there was none, as far as
// both go.
static bool keep_same(ce_asr * a, const float * pcm, size_t n) {
    const size_t same = std::mismatch(a->kept.begin(), a->kept.begin() + std::min(n, a->kept.size()), pcm).first - a->kept.begin();
    const bool is_same = same == std::min(n, a->kept.size());
    while (!a->ends.empty() && a->ends.size() * BLOCK + AFTER > same) a->ends.pop_back();
    const size_t left = a->ends.empty() ? 0 : a->ends.size() * BLOCK + AFTER;
    std::fill(a->kept.begin() + left, a->kept.end(), 0.0f);
    a->kept.resize(left);
    return is_same;
}

// Reads the prompt into the model: its words, and in the marker's place the sound, encoded a block (two seconds) at a time. (llama.cpp
// has this in mtmd-helper.cpp, which also opens sound and picture files and brings two libraries for that: ours are samples already.)
// A block that is whole does not change when more is said, so it is kept, and the next recording that begins with the same samples goes on
// after it. The words after the sound are not read here but given back in `after`. 0: read; 1: told to stop; -1: failed.
static int read_in(ce_asr * a, const mtmd_input_chunks * chunks, const float * pcm, size_t n_pcm, llama_pos & past, std::vector<llama_token> & after) {
    const size_t count = mtmd_input_chunks_size(chunks);
    size_t block = 0;
    bool heard = false;
    past = a->ends.empty() ? a->head : a->ends.back();
    llama_memory_t mem = llama_get_memory(a->ctx);
    if (!llama_memory_seq_rm(mem, NOW, past, -1)) return -1;
    if (a->held > 0) {
        // the words written before make room for the sound that is new
        llama_pos end = past;
        for (size_t c = 0, b = 0; c < count; c++) {
            const mtmd_input_chunk * chunk = mtmd_input_chunks_get(chunks, c);
            if (mtmd_input_chunk_get_type(chunk) == MTMD_INPUT_CHUNK_TYPE_AUDIO && b++ >= a->ends.size()) end += mtmd_input_chunk_get_n_tokens(chunk);
        }
        llama_memory_seq_add(mem, WORDS, a->at, -1, end - a->at);
        a->moving = a->moving || end != a->at;
        a->at = end;
    }
    for (size_t c = 0; c < count; c++) {
        const mtmd_input_chunk * chunk = mtmd_input_chunks_get(chunks, c);
        const auto type = mtmd_input_chunk_get_type(chunk);
        size_t n = 0;
        if (type == MTMD_INPUT_CHUNK_TYPE_TEXT) {
            const llama_token * words = mtmd_input_chunk_get_tokens_text(chunk, &n);
            if (heard) {
                after.insert(after.end(), words, words + n);
            } else if (a->head == 0) {
                for (size_t at = 0; at < n; at += a->n_batch) {
                    const int k = (int) std::min<size_t>(a->n_batch, n - at);
                    const int rc = step(a, words + at, nullptr, k, past, 1, 0);
                    if (rc != 0) return rc == 2 ? 1 : -1;
                    past += k;
                }
                a->head = past;
            }
            continue;
        }
        if (type != MTMD_INPUT_CHUNK_TYPE_AUDIO) return -1;
        heard = true;
        if (block++ < a->ends.size()) continue;
        if (told_to_stop(a)) return 1;
        if (mtmd_encode_chunk(a->mm, chunk) != 0) return told_to_stop(a) ? 1 : -1;
        if (told_to_stop(a)) return 1;
        float * sound = mtmd_get_output_embd(a->mm);
        n = mtmd_input_chunk_get_n_tokens(chunk);
        // a model with positions of more than one part (time, height, width) is given each sound position in all of them
        const int parts = mtmd_decode_use_mrope(a->mm) ? 4 : 1;
        const size_t width = llama_model_n_embd_inp(a->model);
        for (size_t at = 0; at < n; at += a->n_batch) {
            const int k = (int) std::min<size_t>(a->n_batch, n - at);
            const int rc = step(a, nullptr, sound + at * width, k, past, parts, 0);
            if (rc != 0) return rc == 2 ? 1 : -1;
            past += k;
        }
        // whole: all its samples are here, and the few after them that its last frames look at
        const size_t whole = block * BLOCK + AFTER;
        if (whole <= n_pcm) {
            a->kept.insert(a->kept.end(), pcm + a->kept.size(), pcm + whole);
            a->ends.push_back(past);
        }
    }
    return 0;
}

// The likeliest word after the `i`th place the last batch told of
static llama_token likeliest(ce_asr * a, int i) {
    const float * l = llama_get_logits_ith(a->ctx, i);
    return l ? (llama_token) (std::max_element(l, l + llama_vocab_n_tokens(a->vocab)) - l) : -1;
}

static const size_t GUESSED = 48;
// The last words written stand where the sound broke off: this many are asked for again when more of it is there
static const int AGAIN = 16;
// and, when the sound now ends before where it did (it was cut in a quiet place), this many for each second that is gone: twice as many as
// a person says, so that no word stays that is not in it
static const int GONE = 10;

// Writes what the model says after `after` (the prompt's last words), at most `most` words of it, as if one word at a time: the same words.
// (`out` may begin with words that are in the model's memory already; `end` is where the memory of all the words written ends.)
// What was written for the shorter recording before (`guess`) is most of it already: the model is shown the guess whole and asked
// what it would have said at each place of it, which costs a part of asking at each place in turn; it is taken as far as they agree.
// After a word that differs, the guess is taken up again where the last two words written are found in it. 0, 1, -1 as `read_in`.
static int write_out(ce_asr * a, llama_pos past, std::vector<llama_token> next, int most, const std::vector<llama_token> & guess, std::vector<llama_token> & out, llama_pos & end) {
    size_t at = out.size(); // how much of the guess is used up
    bool agreed = at < guess.size();
    for (;;) {
        const int sure = (int) next.size();
        const size_t from = at;
        // (the model's answer for one place is 0.6 MB: a piece of the guess at a time)
        if (agreed) next.insert(next.end(), guess.begin() + at, guess.begin() + std::min(guess.size(), at + GUESSED));
        const int k = (int) next.size(), told = k - sure + 1;
        const int rc = step(a, next.data(), nullptr, k, past, 1, told);
        if (rc != 0) return rc == 2 ? 1 : -1;
        if (told_to_stop(a)) return 1;
        int same = 0;
        llama_token t;
        for (;; same++) {
            t = likeliest(a, sure - 1 + same);
            if (t < 0) return -1;
            end = past + sure + same;
            if (llama_vocab_is_eog(a->vocab, t) || (int) out.size() >= most) return 0;
            out.push_back(t);
            if (same >= k - sure || t != guess[from + same]) break;
        }
        past += sure + same;
        if (same < k - sure && !llama_memory_seq_rm(llama_get_memory(a->ctx), NOW, past, -1)) return -1;
        at = from + (agreed ? same : 0);
        next.assign(1, t);
        // the guess goes on with it, or is taken up again after the last two words, if it has them
        agreed = agreed && same == k - sure && at < guess.size() && guess[at] == t && ++at < guess.size();
        const size_t w = out.size();
        for (size_t g = at + 1; w >= 2 && g < guess.size() && !agreed; g++) {
            if (guess[g - 1] == out[w - 2] && guess[g] == out[w - 1] && g + 1 < guess.size()) {
                at = g + 1;
                agreed = true;
            }
        }
    }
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
ce_asr * ce_asr_open(const char * model_path, const char * mmproj_path, int use_gpu, int threads, const std::atomic<unsigned char> * stop, char * why, size_t room) {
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
    cp.n_seq_max = 2;
    cp.kv_unified = true;
    cp.n_batch = 2048;
    cp.n_ubatch = 2048;
    cp.n_threads = threads > 0 ? threads : 4;
    cp.n_threads_batch = cp.n_threads;
    llama_context * c = llama_init_from_model(m, cp);
    if (!c) { llama_model_free(m); say(why, room, "the speech model has no room to run"); return nullptr; }
    ce_asr * a = new (std::nothrow) ce_asr{m, c, nullptr, llama_model_get_vocab(m), (int) cp.n_batch, stop, {}, {}, {}, 0, {}, 0, 0, 0, false};
    if (!a) { llama_free(c); llama_model_free(m); return nullptr; }
    llama_set_abort_callback(c, stop_words, a);
    mtmd_context_params xp = mtmd_context_params_default();
    xp.cb_eval = stop_sound;
    xp.cb_eval_user_data = a;
    xp.use_gpu = use_gpu != 0;
    xp.n_threads = cp.n_threads;
    xp.print_timings = false;
    xp.warmup = true; // the first encode is done now, where the graphs and the shaders are made, not at the first dictation
    mtmd_context * mm = mtmd_init_from_file(mmproj_path, m, xp);
    if (!mm) { delete a; llama_free(c); llama_model_free(m); say(why, room, "the speech model's audio part could not be loaded"); return nullptr; }
    if (!mtmd_support_audio(mm)) { delete a; mtmd_free(mm); llama_free(c); llama_model_free(m); say(why, room, "this model does not take sound"); return nullptr; }
    a->mm = mm;
    if (use_gpu) {
        // the graphics card makes its programs the first time it is asked (seconds, once; the driver keeps them after): ask now, with a second of
        // quiet, so that the first dictation is not the one that waits. Its answer is nothing.
        std::vector<float> quiet(16000, 0.0f);
        char sink[256], lang[32];
        ce_asr_run(a, quiet.data(), (int) quiet.size(), "", "", 0, 6, sink, sizeof sink, lang, sizeof lang, nullptr, 0);
    }
    return a;
}

void ce_asr_close(ce_asr * a) {
    if (!a) return;
    forget(a);
    mtmd_free(a->mm);
    llama_free(a->ctx);
    llama_model_free(a->model);
    delete a;
}

// Lets go of what a recording left (`more`).
void ce_asr_forget(ce_asr * a) {
    if (a) forget(a);
}

// Recognises `n` 16 kHz samples. `context` (may be empty): words to expect, which the model takes in its system text.
// `language` (may be empty): the language's name ("English"), which skips its guessing. Writes the transcript, NUL ended,
// to `out`; returns its length, -1 (and `why`), or -2 when it was told to stop. `more`: the recording goes on, and what was read of it
// is kept for the call with the rest; without it nothing of the sound is kept, unless it was told to stop (then `ce_asr_forget` or the
// next call lets go of it).
int ce_asr_run(ce_asr * a, const float * pcm, int n, const char * context, const char * language, int more, int max_new, char * out, int cap, char * lang_out, int lang_cap, char * why, size_t room) {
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
    // what was kept is of this recording if it began with the same samples, and was read after the same words
    const std::string before = context ? context : "";
    if (a->context != before) forget(a);
    const bool same = keep_same(a, pcm, (size_t) n);
    llama_memory_t mem = llama_get_memory(a->ctx);
    // the words written for sound that is another now are only a guess
    const int gone = (size_t) n < a->heard ? (int) ((a->heard - (size_t) n) * GONE / 16000) + 1 : 0;
    a->held = same ? std::min(a->held, (int) a->guess.size() - AGAIN - gone) : 0;
    if (a->held <= 0) { a->held = 0; llama_memory_seq_rm(mem, WORDS, -1, -1); }
    a->context = before;
    std::vector<llama_token> after, wrote;
    const std::vector<llama_token> guess = a->guess;
    llama_pos past = 0, end = 0;
    rc = read_in(a, chunks, pcm, (size_t) n, past, after);
    mtmd_input_chunks_free(chunks);
    const bool written = rc == 0;
    if (written) {
        const llama_pos words = past;
        const int prompt = (int) after.size();
        if (a->held > 0) {
            // all but the last of the words that stay, which is what the next is asked after
            past += prompt + a->held - 1;
            wrote.assign(guess.begin(), guess.begin() + a->held);
            after.assign(1, wrote.back());
            llama_memory_seq_rm(mem, WORDS, past, -1);
            llama_memory_seq_cp(mem, WORDS, NOW, -1, -1);
            end = past;
        }
        rc = write_out(a, past, after, max_new, guess, wrote, end);
        llama_memory_seq_rm(mem, WORDS, -1, -1);
        llama_memory_seq_cp(mem, NOW, WORDS, words, end);
        a->at = words;
        a->held = std::max(0, std::min((int) wrote.size(), end - words - prompt));
        a->heard = (size_t) n;
    }
    // told to stop, it is asked again: what it has read is kept then too
    if (rc < 0 || (rc == 0 && !more)) {
        forget(a);
    } else {
        // told to stop before it had written as much as was known already: that is still the better guess, and of the words in the
        // model's memory those stay that are the guess's too
        if (written && (rc == 0 || wrote.size() >= guess.size())) a->guess = wrote;
        const size_t both = std::min(wrote.size(), a->guess.size());
        const int same = (int) (std::mismatch(wrote.begin(), wrote.begin() + both, a->guess.begin()).first - wrote.begin());
        if (written) a->held = std::min(a->held, same);
    }
    if (rc == 1) return -2;
    if (rc != 0) { say(why, room, "the sound could not be run through the model"); return -1; }
    std::string raw;
    for (llama_token t : wrote) {
        char piece[256];
        int k = llama_token_to_piece(a->vocab, t, piece, sizeof piece, 0, /*special=*/true);
        if (k < 0) { say(why, room, "a word of the answer is too long"); return -1; }
        raw.append(piece, k);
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
