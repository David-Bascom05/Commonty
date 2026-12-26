// Commonty's thin C layer over llama.h (docs/design/dictation.md,
// Dependencies): load a model, run one chat turn greedily. Flat arguments
// only; no sampling choices reach the caller (temperature 0, always).
#include "shim_log.h"
#include "llama.h"
#include "shim_dev.h"
#include <cstring>
#include <new>
#include <string>
#include <vector>

extern "C" {

struct ce_llama {
    llama_model * model;
    llama_context * ctx;
    llama_sampler * smpl;
    const llama_vocab * vocab;
};

static bool g_backends = false;

ce_llama * ce_llama_open(const char * path, int n_ctx, int n_gpu_layers, int threads) {
    ce_quiet();
    if (!g_backends) { llama_backend_init(); g_backends = true; }
    llama_model_params mp = llama_model_default_params();
    // the strongest graphics device alone, or the processor
    ggml_backend_dev_t gpu = n_gpu_layers > 0 ? ce_pick_gpu(nullptr, nullptr) : nullptr;
    ggml_backend_dev_t only[2] = {gpu, nullptr};
    if (gpu) {
        mp.devices = only;
        mp.main_gpu = 0;
        mp.n_gpu_layers = n_gpu_layers;
    } else {
        mp.n_gpu_layers = 0;
    }
    mp.use_mmap = true;
    llama_model * m = llama_model_load_from_file(path, mp);
    if (!m) return nullptr;
    llama_context_params cp = llama_context_default_params();
    cp.n_ctx = n_ctx > 0 ? n_ctx : 4096;
    cp.n_batch = cp.n_ctx;
    cp.n_threads = threads > 0 ? threads : 4;
    cp.n_threads_batch = cp.n_threads;
    llama_context * c = llama_init_from_model(m, cp);
    if (!c) { llama_model_free(m); return nullptr; }
    llama_sampler * s = llama_sampler_chain_init(llama_sampler_chain_default_params());
    llama_sampler_chain_add(s, llama_sampler_init_greedy());
    ce_llama * l = new (std::nothrow) ce_llama{m, c, s, llama_model_get_vocab(m)};
    if (!l) { llama_sampler_free(s); llama_free(c); llama_model_free(m); }
    return l;
}

void ce_llama_close(ce_llama * l) {
    if (!l) return;
    llama_sampler_free(l->smpl);
    llama_free(l->ctx);
    llama_model_free(l->model);
    delete l;
}

// One chat turn with the model's own template: `system` (may be empty) and
// `user`, then at most `max_new` tokens, written to `out` (NUL-terminated,
// cut at `cap`). Returns the bytes written, or -1 on failure.
int ce_llama_chat(ce_llama * l, const char * system, const char * user, int max_new, char * out, int cap) {
    if (!l || !user || !out || cap <= 0) return -1;
    std::vector<llama_chat_message> msgs;
    if (system && *system) msgs.push_back({"system", system});
    msgs.push_back({"user", user});
    const char * tmpl = llama_model_chat_template(l->model, nullptr);
    std::string prompt;
    if (tmpl) {
        int need = llama_chat_apply_template(tmpl, msgs.data(), msgs.size(), true, nullptr, 0);
        if (need < 0) return -1;
        prompt.resize(need);
        if (llama_chat_apply_template(tmpl, msgs.data(), msgs.size(), true, prompt.data(), need) < 0) return -1;
    } else {
        for (auto & m : msgs) { prompt += m.content; prompt += "\n"; }
    }
    // A model whose template has a thinking mode (Qwen3.5) thinks before it answers unless the template's
    // own switch says not to: that is eighty seconds and a thousand tokens for a cleaned sentence on a
    // laptop's CPU, and the answer comes wrapped in the thinking. The switch is the empty think block the
    // template writes itself when thinking is off.
    if (tmpl && std::strstr(tmpl, "<think>") && prompt.find("<think>") == std::string::npos) prompt += "<think>\n\n</think>\n\n";
    int n = -llama_tokenize(l->vocab, prompt.c_str(), prompt.size(), nullptr, 0, true, true);
    if (n <= 0) return -1;
    std::vector<llama_token> toks(n);
    if (llama_tokenize(l->vocab, prompt.c_str(), prompt.size(), toks.data(), n, true, true) < 0) return -1;
    if (n + max_new > (int) llama_n_ctx(l->ctx)) return -1;
    llama_memory_clear(llama_get_memory(l->ctx), true);
    llama_sampler_reset(l->smpl);
    llama_batch b = llama_batch_get_one(toks.data(), n);
    std::string text;
    for (int i = 0; i < max_new; i++) {
        if (llama_decode(l->ctx, b) != 0) return -1;
        llama_token t = llama_sampler_sample(l->smpl, l->ctx, -1);
        if (llama_vocab_is_eog(l->vocab, t)) break;
        char piece[256];
        int k = llama_token_to_piece(l->vocab, t, piece, sizeof piece, 0, true);
        if (k < 0) return -1;
        text.append(piece, k);
        b = llama_batch_get_one(&t, 1);
    }
    int w = (int) text.size() < cap - 1 ? (int) text.size() : cap - 1;
    std::memcpy(out, text.data(), w);
    out[w] = 0;
    return w;
}

}
