// Commonty's thin C layer over llama.cpp's audio input (mtmd): Qwen3-ASR, a speech recogniser that is a small
// language model fed the sound's encoding. Flat arguments only; the answer is greedy.
//
// Dictation asks about the same sound again and again while the person speaks, each time a little longer, and once more
// at the end. Three things of the pass before are kept so that the next one does not do them again; none changes what the
// model is asked or how its answer is chosen:
// - the sound's encoding goes in stretches of eight seconds that do not see each other: a stretch whose spectrum is the
//   same, number for number, keeps its encoding;
// - what the language model has read up to the first thing that differs stays read;
// - what it said last time is put to it as a guess: all of the guess is read at once, and each word of it stands only if it
//   is the word the model would choose there. From the first that is not, it writes on by itself.
#include "llama.h"
#include "mtmd.h"
#include "mtmd-helper.h"
#include "mtmd-audio.h"
#include "clip.h"
#include "shim_dev.h"
#include <algorithm>
#include <cstdlib>
#include <cstdio>
#include <cstring>
#include <memory>
#include <new>
#include <string>
#include <vector>

// One part of what the model reads: some text, or a stretch of sound
struct ce_part {
    std::vector<llama_token> text;
    std::vector<float> mel;
    llama_pos end = 0; // where it ends in the model's memory
};

extern "C" {

struct ce_asr {
    llama_model * model;
    llama_context * ctx;
    mtmd_context * mm;
    const llama_vocab * vocab;
    int n_batch;
    // the audio part's numbers without its weights, to see the spectrum the encoder is given
    clip_ctx * shape;
    std::unique_ptr<mtmd_audio_preprocessor> spectrum;
    std::vector<ce_part> read; // what the language model has read, in order
    std::vector<llama_token> said; // what it answered last, its language with it
};

int ce_asr_run(ce_asr * a, const float * pcm, int n, const char * context, const char * language, int so_far, int max_new, char * out, int cap, char * lang_out, int lang_cap, char * why, size_t room);

static void say(char * why, size_t room, const char * what) {
    if (why && room) std::snprintf(why, room, "%s", what);
}

static bool g_asr_backends = false;

// The person's sound and words, gone from this process
static void forget(ce_asr * a) {
    for (ce_part & p : a->read) {
        std::fill(p.mel.begin(), p.mel.end(), 0.0f);
        std::fill(p.text.begin(), p.text.end(), 0);
    }
    a->read.clear();
    std::fill(a->said.begin(), a->said.end(), 0);
    a->said.clear();
    llama_memory_clear(llama_get_memory(a->ctx), true);
}

// The word the model chooses at the `i`th place it was asked about (-1: the last): the likeliest, the first of equals
static llama_token choose(ce_asr * a, int i) {
    const float * p = llama_get_logits_ith(a->ctx, i);
    return p ? (llama_token) (std::max_element(p, p + llama_vocab_n_tokens(a->vocab)) - p) : LLAMA_TOKEN_NULL;
}

// The answer, word by word, from where the model stands; `guess`: what it may be. False: the model failed
static bool answer(ce_asr * a, llama_pos at, const std::vector<llama_token> & guess, int most, std::vector<llama_token> & said) {
    const int most_at_once = 48;
    llama_batch b = llama_batch_init(most_at_once + 1, 0, 1);
    size_t g = 0; // how far in the guess the answer is
    bool ok = true;
    llama_token t = choose(a, -1);
    while (true) {
        if (t == LLAMA_TOKEN_NULL) { ok = false; break; }
        if ((int) said.size() >= most || llama_vocab_is_eog(a->vocab, t)) break;
        said.push_back(t);
        // where the guess goes on after this word: here, or, after a word it did not have, at the next place with the last two
        size_t from = guess.size();
        if (g < guess.size() && guess[g] == t) {
            from = g + 1;
        } else if (said.size() > 1) {
            for (size_t k = g > 4 ? g - 4 : 0; k + 1 < guess.size() && k < g + 12; k++) {
                if (guess[k] == said[said.size() - 2] && guess[k + 1] == t) { from = k + 2; break; }
            }
        }
        b.n_tokens = 0;
        auto put = [&](llama_token x) {
            const int i = b.n_tokens++;
            b.token[i] = x;
            b.pos[i] = at + i;
            b.n_seq_id[i] = 1;
            b.seq_id[i][0] = 0;
            b.logits[i] = 1;
        };
        put(t);
        for (size_t k = from; k < guess.size() && b.n_tokens <= most_at_once && (int) said.size() + b.n_tokens <= most; k++) put(guess[k]);
        if (llama_decode(a->ctx, b) != 0) { ok = false; break; }
        int stood = 1;
        t = choose(a, 0);
        while (stood < b.n_tokens && b.token[stood] == t && !llama_vocab_is_eog(a->vocab, t)) {
            said.push_back(t);
            t = choose(a, stood++);
        }
        at += stood;
        if (from < guess.size()) g = from + stood - 1;
        // the words of the guess that did not stand were never said
        if (stood < b.n_tokens && !llama_memory_seq_rm(llama_get_memory(a->ctx), 0, at, -1)) { ok = false; break; }
    }
    llama_batch_free(b);
    return ok;
}

// `use_gpu`: the model's layers and the audio encoder go to the best device ggml finds (when this build has one); the
// caller opens again with 0 if that fails. `why` says what failed.
ce_asr * ce_asr_open(const char * model_path, const char * mmproj_path, int use_gpu, int threads, char * why, size_t room) {
    if (!g_asr_backends) { llama_backend_init(); g_asr_backends = true; }
    llama_model_params mp = llama_model_default_params();
    // the strongest graphics device alone (the model and its audio part both on it), or the processor
    ggml_backend_dev_t gpu = use_gpu ? ce_pick_gpu(nullptr, nullptr) : nullptr;
    ggml_backend_dev_t only[2] = {gpu, nullptr};
    if (gpu) {
        mp.devices = only;
        mp.n_gpu_layers = 999;
        mp.main_gpu = 0;
        setenv("MTMD_BACKEND_DEVICE", ggml_backend_dev_name(gpu), 1);
    } else {
        mp.n_gpu_layers = 0;
        unsetenv("MTMD_BACKEND_DEVICE");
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
    ce_asr * a = new (std::nothrow) ce_asr{m, c, mm, llama_model_get_vocab(m), (int) cp.n_batch, nullptr, nullptr, {}, {}};
    if (!a) { mtmd_free(mm); llama_free(c); llama_model_free(m); return nullptr; }
    clip_context_params sp{};
    sp.flash_attn_type = CLIP_FLASH_ATTN_TYPE_DISABLED;
    sp.image_min_tokens = sp.image_max_tokens = -1;
    sp.no_alloc = true;
    clip_init_result shape = clip_init(mmproj_path, sp);
    if (shape.ctx_v) clip_free(shape.ctx_v);
    a->shape = shape.ctx_a;
    // without it every pass does all of its work, as the first does
    if (a->shape && clip_get_projector_type(a->shape) == PROJECTOR_TYPE_QWEN3A) {
        a->spectrum = std::make_unique<mtmd_audio_preprocessor_qwen3a>(a->shape);
        a->spectrum->initialize();
    }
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
    a->spectrum.reset();
    if (a->shape) clip_free(a->shape);
    mtmd_free(a->mm);
    llama_free(a->ctx);
    llama_model_free(a->model);
    delete a;
}

// Nothing of a sound asked about `so_far` stays
void ce_asr_forget(ce_asr * a) {
    if (a) forget(a);
}

// Recognises `n` 16 kHz samples. `context` (may be empty): words to expect, which the model takes in its system text.
// `language` (may be empty): the language's name ("English"), which skips its guessing. Writes the transcript, NUL ended,
// to `out`; returns its length, or -1 (and `why`). `so_far`: the person is still speaking and the same sound comes again,
// longer; without it nothing of the sound or the words stays here.
int ce_asr_run(ce_asr * a, const float * pcm, int n, const char * context, const char * language, int so_far, int max_new, char * out, int cap, char * lang_out, int lang_cap, char * why, size_t room) {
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
    std::vector<mtmd_audio_mel> mels;
    if (a->spectrum) a->spectrum->preprocess(pcm, (size_t) n, mels);
    std::vector<ce_part> parts(mtmd_input_chunks_size(chunks));
    size_t stretch = 0;
    for (size_t i = 0; i < parts.size(); i++) {
        const mtmd_input_chunk * c = mtmd_input_chunks_get(chunks, i);
        if (mtmd_input_chunk_get_type(c) == MTMD_INPUT_CHUNK_TYPE_TEXT) {
            size_t k = 0;
            const llama_token * tk = mtmd_input_chunk_get_tokens_text(c, &k);
            parts[i].text.assign(tk, tk + k);
        } else if (stretch < mels.size()) {
            parts[i].mel = std::move(mels[stretch++].data);
        }
    }
    // as far as the pass before read the same; the last part is always read again, for what comes after it
    size_t same = 0;
    while (same + 1 < parts.size() && same < a->read.size() && a->read[same].text == parts[same].text && a->read[same].mel == parts[same].mel
           && !(parts[same].text.empty() && parts[same].mel.empty())) {
        parts[same].end = a->read[same].end;
        same++;
    }
    llama_pos n_past = same ? parts[same - 1].end : 0;
    std::vector<llama_token> guess;
    guess.swap(a->said);
    if (same == 0) llama_memory_clear(llama_get_memory(a->ctx), true);
    else if (!llama_memory_seq_rm(llama_get_memory(a->ctx), 0, n_past, -1)) rc = -1;
    for (size_t i = same; rc == 0 && i < parts.size(); i++) {
        rc = mtmd_helper_eval_chunk_single(a->mm, a->ctx, mtmd_input_chunks_get(chunks, i), n_past, 0, a->n_batch, i + 1 == parts.size(), &n_past);
        parts[i].end = n_past;
    }
    mtmd_input_chunks_free(chunks);
    a->read = std::move(parts);
    if (rc != 0) { forget(a); say(why, room, "the sound could not be run through the model"); return -1; }
    // a guess begins with the language or not, as this answer will
    std::vector<llama_token> tag_tokens(8);
    int k = llama_tokenize(a->vocab, "<asr_text>", 10, tag_tokens.data(), (int32_t) tag_tokens.size(), false, true);
    if (k == 1 && language && *language) {
        auto it = std::find(guess.begin(), guess.end(), tag_tokens[0]);
        if (it != guess.end()) guess.erase(guess.begin(), it + 1);
    }
    std::vector<llama_token> said;
    if (!answer(a, n_past, guess, max_new, said)) { forget(a); say(why, room, "the answer broke off"); return -1; }
    std::string raw;
    for (llama_token t : said) {
        char piece[256];
        int len = llama_token_to_piece(a->vocab, t, piece, sizeof piece, 0, /*special=*/true);
        if (len < 0) { forget(a); say(why, room, "a word of the answer is too long"); return -1; }
        raw.append(piece, len);
    }
    if (so_far) a->said = std::move(said);
    else forget(a);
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
