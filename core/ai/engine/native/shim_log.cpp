// What the libraries write to the program's own output: warnings and errors only. The rest is a line for each part of a model, and the
// text a model is asked with (a person's names and words, their messages), which has no place in the system's journal.
#include "shim_log.h"
#include "ggml.h"
#ifndef COMMONTY_NETS_ONLY
#include "llama.h"
#include "mtmd.h"
#include "whisper.h"
#endif
#include <cstdio>

static void say(ggml_log_level level, const char * text, void *) {
    // a line goes on in pieces, each marked as the rest of the one before
    static thread_local bool on = false;
    if (level != GGML_LOG_LEVEL_CONT) on = level == GGML_LOG_LEVEL_WARN || level == GGML_LOG_LEVEL_ERROR;
    if (on) std::fputs(text, stderr);
}

void ce_quiet() {
    static const bool done = [] {
        ggml_log_set(say, nullptr);
#ifndef COMMONTY_NETS_ONLY
        llama_log_set(say, nullptr);
        mtmd_log_set(say, nullptr);
        whisper_log_set(say, nullptr);
#endif
        return true;
    }();
    (void) done;
}
