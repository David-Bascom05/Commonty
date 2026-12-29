// Commonty's thin C layer over whisper.h (docs/design/dictation.md,
// Dependencies). Flat arguments only, so the Rust side never mirrors a
// whisper struct and a library update cannot silently change a layout.
#include "whisper.h"
#include "shim_dev.h"
#include "shim_eight.h"
#include "shim_log.h"
#include <cstring>
#include <cstdlib>
#include <new>
#include <thread>

extern "C" {

struct ce_whisper {
    whisper_context * ctx;
};

// Opens a model file. Returns null on any failure.
ce_whisper * ce_whisper_open(const char * path, int use_gpu) {
    ce_quiet();
    whisper_context_params p = whisper_context_default_params();
    p.use_gpu = use_gpu != 0;
    if (p.use_gpu) {
        // whisper counts the graphics devices in ggml's order: the strongest, not the first
        int ordinal = -1;
        if (ce_pick_gpu(&ordinal, nullptr)) p.gpu_device = ordinal; else p.use_gpu = false;
    }
    // on the processor eight bits a weight are quicker than the five of the file; a graphics card has no trouble with five
    bool five = false;
    whisper_context * c = p.use_gpu ? nullptr : ce_whisper_eight(path, p, (int) std::thread::hardware_concurrency(), five);
    if (!c && !five) c = whisper_init_from_file_with_params(path, p);
    if (!c) return nullptr;
    ce_whisper * w = new (std::nothrow) ce_whisper{c};
    if (!w) whisper_free(c);
    return w;
}

void ce_whisper_close(ce_whisper * w) {
    if (!w) return;
    whisper_free(w->ctx);
    delete w;
}

// Recognises 16 kHz mono f32 samples. `lang` is a code or "auto" (null is
// auto); never translates. Returns 0 on success, and gives up when another
// thread sets `hurry` (null: never).
int ce_whisper_run(ce_whisper * w, const float * pcm, int n, const char * lang, int threads, int narrow, const int * hurry) {
    if (!w || !pcm || n <= 0) return -1;
    whisper_full_params p = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    p.print_progress = false;
    p.print_realtime = false;
    p.print_timestamps = false;
    p.print_special = false;
    p.translate = false;
    p.no_context = true;
    p.n_threads = threads > 0 ? threads : 4;
    // whisper looks at a 30 second window whatever it is given; for a dictation of a few seconds most of that is
    // silence it computes anyway. `narrow` looks at the length of the speech and a little more: about three times
    // faster on a CPU, and on most speech the same words. Not on all: the model sometimes says a sentence twice or
    // runs on, which the caller notices and asks again with the whole window (narrow = 0).
    const double seconds = (double) n / 16000.0;
    if (narrow) {
        const int ctx_max = whisper_n_audio_ctx(w->ctx);
        int want = (int) (seconds * 50.0) + 100;
        if (want < 500) want = 500;
        p.audio_ctx = want < ctx_max ? want : 0;
        // unsure of a sentence, whisper.cpp says it again up to five times, a little wilder each time; the caller has a
        // better second try, the whole window
        p.temperature_inc = 0.0f;
    }
    // what a person can say in this time, in tokens, with room: a model that runs on is stopped there, not in
    // half a minute
    p.max_tokens = (int) (seconds * 10.0) + 32;
    p.language = (lang && std::strcmp(lang, "auto") != 0) ? lang : "auto";
    // whisper.cpp's detect_language means "say the language and stop, recognise nothing": the language "auto" is what asks it to guess and go on
    p.detect_language = false;
    if (hurry) {
        p.abort_callback = [](void * h) { return *(const volatile int *) h != 0; };
        p.abort_callback_user_data = const_cast<int *>(hurry);
    }
    return whisper_full(w->ctx, p, pcm, n);
}

int ce_whisper_segments(ce_whisper * w) { return w ? whisper_full_n_segments(w->ctx) : 0; }
// start and end in milliseconds
long long ce_whisper_t0(ce_whisper * w, int i) { return whisper_full_get_segment_t0(w->ctx, i) * 10; }
long long ce_whisper_t1(ce_whisper * w, int i) { return whisper_full_get_segment_t1(w->ctx, i) * 10; }
const char * ce_whisper_text(ce_whisper * w, int i) { return whisper_full_get_segment_text(w->ctx, i); }
float ce_whisper_no_speech(ce_whisper * w, int i) { return whisper_full_get_segment_no_speech_prob(w->ctx, i); }
const char * ce_whisper_lang(ce_whisper * w) { return whisper_lang_str(whisper_full_lang_id(w->ctx)); }

}

// Silero voice activity detection through whisper.cpp's own VAD.
extern "C" {

struct ce_vad {
    whisper_vad_context * ctx;
};

ce_vad * ce_vad_open(const char * path, int threads) {
    ce_quiet();
    whisper_vad_context_params p = whisper_vad_default_context_params();
    p.use_gpu = false; // the VAD is tiny; the CPU is faster than a GPU round trip
    p.n_threads = threads > 0 ? threads : 2;
    whisper_vad_context * c = whisper_vad_init_from_file_with_params(path, p);
    if (!c) return nullptr;
    ce_vad * v = new (std::nothrow) ce_vad{c};
    if (!v) whisper_vad_free(c);
    return v;
}

void ce_vad_close(ce_vad * v) {
    if (!v) return;
    whisper_vad_free(v->ctx);
    delete v;
}

// Finds speech in 16 kHz mono samples. Writes up to `cap` (start, end) pairs, in
// seconds, to `out` and returns how many were found; -1 on failure.
int ce_vad_segments(ce_vad * v, const float * pcm, int n, float threshold, int min_speech_ms, int min_silence_ms, int pad_ms, float * out, int cap) {
    if (!v || !pcm || n <= 0 || !out || cap <= 0) return -1;
    whisper_vad_params p = whisper_vad_default_params();
    p.threshold = threshold;
    p.min_speech_duration_ms = min_speech_ms;
    p.min_silence_duration_ms = min_silence_ms;
    p.speech_pad_ms = pad_ms;
    whisper_vad_segments * s = whisper_vad_segments_from_samples(v->ctx, p, pcm, n);
    if (!s) return -1;
    int total = whisper_vad_segments_n_segments(s);
    int k = total < cap ? total : cap;
    for (int i = 0; i < k; i++) {
        out[2 * i] = whisper_vad_segments_get_segment_t0(s, i) / 100.0f; // centiseconds to seconds
        out[2 * i + 1] = whisper_vad_segments_get_segment_t1(s, i) / 100.0f;
    }
    whisper_vad_free_segments(s);
    return k;
}

}

extern "C" void ce_gpu_report_c(char * out, size_t cap) { ce_gpu_report(out, cap); }
