// Commonty's thin C layer over whisper.h (docs/design/dictation.md,
// Dependencies). Flat arguments only, so the Rust side never mirrors a
// whisper struct and a library update cannot silently change a layout.
#include "whisper.h"
#include <cstring>
#include <new>

extern "C" {

struct ce_whisper {
    whisper_context * ctx;
};

// Opens a model file. Returns null on any failure.
ce_whisper * ce_whisper_open(const char * path, int use_gpu) {
    whisper_context_params p = whisper_context_default_params();
    p.use_gpu = use_gpu != 0;
    whisper_context * c = whisper_init_from_file_with_params(path, p);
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
// auto); never translates. Returns 0 on success.
int ce_whisper_run(ce_whisper * w, const float * pcm, int n, const char * lang, int threads) {
    if (!w || !pcm || n <= 0) return -1;
    whisper_full_params p = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    p.print_progress = false;
    p.print_realtime = false;
    p.print_timestamps = false;
    p.print_special = false;
    p.translate = false;
    p.no_context = true;
    p.n_threads = threads > 0 ? threads : 4;
    p.language = (lang && std::strcmp(lang, "auto") != 0) ? lang : "auto";
    p.detect_language = !(lang && std::strcmp(lang, "auto") != 0);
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
