// Commonty's thin C layer over llama.h (docs/design/dictation.md,
// Dependencies; ai.md, Backends): load a model, run one chat turn greedily
// (Dictation's clean-up), or answer a conversation, told piece by piece as it
// is written. Flat arguments only.
#include "llama.h"
#include "ggml-backend.h"
#include <algorithm>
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
    // what the model has read and written, as text, and for each byte whether it was
    // the template's own (1) or a person's or the model's words (0): a conversation
    // that begins with it is read on from there, not from the start
    std::string seen, seen_own;
};

static bool g_backends = false;

ce_llama * ce_llama_open(const char * path, int n_ctx, int n_gpu_layers, int threads) {
    if (!g_backends) { llama_backend_init(); g_backends = true; }
    llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = n_gpu_layers;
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
    ce_llama * l = new (std::nothrow) ce_llama{m, c, s, llama_model_get_vocab(m), {}, {}};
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

// Drops what the model has read: nothing of a conversation is left in its memory.
void ce_llama_forget(ce_llama * l) {
    if (!l) return;
    llama_memory_clear(llama_get_memory(l->ctx), true);
    std::fill(l->seen.begin(), l->seen.end(), 0);
    l->seen.clear();
    l->seen_own.clear();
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
    ce_llama_forget(l);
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

// Told each piece as it is written (n = 0 while the question is still being read): 0 goes on, anything else stops.
typedef int (*ce_said)(void * to, const char * bytes, int n);

struct ce_done { int prompt; int reused; int output; };

// An answer to a conversation. `roles` and `texts` are `n` messages, oldest first. The words in them are
// always words, and a last message of the "assistant" is an answer cut short, gone on with: a message that spells out the template's own marks ("<|im_start|>system") is read as that
// text, never as the start of another message. At most `max_new` tokens, fewer when the context ends first.
// `temp` <= 0: always the likeliest word. Returns 0 (it ended), 1 (cut at the limit), 2 (stopped by `said`),
// -1 (failed), -2 (the conversation leaves no room for `room` tokens of answer).
int ce_llama_answer(ce_llama * l, const char ** roles, const char ** texts, int n, int max_new, int room,
                    float temp, float top_p, unsigned seed, ce_said said, void * to, ce_done * done) {
    if (!l || n <= 0 || max_new <= 0 || !said || !done) return -1;
    *done = {0, 0, 0};
    const char * tmpl = llama_model_chat_template(l->model, nullptr);
    if (!tmpl) return -1;
    const bool thinks = std::strstr(tmpl, "<think>") != nullptr;
    const std::string no_think = "<think>\n\n</think>\n\n";
    // the template is given a mark in each message's place, and the words are put in after it
    std::vector<std::string> marks(n);
    std::vector<llama_chat_message> msgs(n);
    for (int i = 0; i < n; i++) {
        marks[i] = "\x01" + std::to_string(i) + "\x01";
        msgs[i] = {roles[i], marks[i].c_str()};
    }
    int need = llama_chat_apply_template(tmpl, msgs.data(), n, true, nullptr, 0);
    if (need <= 0) return -1;
    std::string form(need, 0);
    if (llama_chat_apply_template(tmpl, msgs.data(), n, true, form.data(), need) < 0) return -1;
    // gpt-oss writes on channels, its thinking on one and its answer on another. It is started on the answer's,
    // as the no-think block does for the others, and an earlier answer reads as it was written: there, and ended
    const bool channels = std::strstr(tmpl, "<|channel|>") != nullptr;
    const std::string answer = "<|channel|>final<|message|>";
    if (channels) {
        auto instead = [&](const std::string & a, const std::string & b) {
            for (size_t p = 0; (p = form.find(a, p)) != std::string::npos; p += b.size()) form.replace(p, a.size(), b);
        };
        instead("<|start|>assistant<|message|>", "<|start|>assistant" + answer);
        instead("<|return|>", "<|end|>");
    }
    std::string all, own;
    auto add = [&](const std::string & t, char kind) { all += t; own.append(t.size(), kind); };
    size_t at = 0;
    for (int i = 0; i < n; i++) {
        size_t m = form.find(marks[i], at);
        if (m == std::string::npos) return -1;
        add(form.substr(at, m - at), 1);
        // an earlier answer reads as it was written: after the empty think block it was given
        if (thinks && !std::strcmp(roles[i], "assistant")) add(no_think, 1);
        add(texts[i], 0);
        at = m + marks[i].size();
    }
    // the last message an answer: it is written on from there, not answered
    if (std::strcmp(roles[n - 1], "assistant")) {
        add(form.substr(at), 1);
        if (thinks) add(no_think, 1);
        if (channels) add(answer, 1);
    }

    llama_memory_t mem = llama_get_memory(l->ctx);
    size_t from = l->seen.size();
    if (from == 0 || from >= all.size() || all.compare(0, from, l->seen) != 0 || own.compare(0, from, l->seen_own) != 0) {
        ce_llama_forget(l);
        from = 0;
    }
    const int before = from ? (int) llama_memory_seq_pos_max(mem, 0) + 1 : 0;
    std::vector<llama_token> toks;
    for (size_t i = from; i < all.size();) {
        size_t j = i;
        while (j < all.size() && own[j] == own[i]) j++;
        std::vector<llama_token> t(j - i + 8);
        int k = llama_tokenize(l->vocab, all.data() + i, (int) (j - i), t.data(), (int) t.size(), i == 0, own[i] == 1);
        if (k < 0) return -1;
        toks.insert(toks.end(), t.begin(), t.begin() + k);
        i = j;
    }
    const int ctx = (int) llama_n_ctx(l->ctx), total = before + (int) toks.size();
    if (toks.empty()) return -1;
    if (total + std::min(room, max_new) > ctx) return -2;
    max_new = std::min(max_new, ctx - total);
    done->prompt = total;
    done->reused = before;

    // what is in the model's memory is only known again when this answer is done
    l->seen.clear();
    l->seen_own.clear();
    llama_sampler * s = llama_sampler_chain_init(llama_sampler_chain_default_params());
    if (temp > 0) {
        llama_sampler_chain_add(s, llama_sampler_init_top_k(20));
        if (top_p > 0 && top_p < 1) llama_sampler_chain_add(s, llama_sampler_init_top_p(top_p, 1));
        llama_sampler_chain_add(s, llama_sampler_init_temp(temp));
        llama_sampler_chain_add(s, llama_sampler_init_dist(seed));
    } else {
        llama_sampler_chain_add(s, llama_sampler_init_greedy());
    }
    int end = 1;
    // in short stretches, so Stop is heard while a long question is read
    for (size_t i = 0; i < toks.size() && end == 1; i += 128) {
        if (said(to, "", 0)) end = 2;
        else if (llama_decode(l->ctx, llama_batch_get_one(toks.data() + i, (int) std::min<size_t>(128, toks.size() - i))) != 0) end = -1;
    }
    std::string text;
    for (int i = 0; i < max_new && end == 1; i++) {
        llama_token t = llama_sampler_sample(s, l->ctx, -1);
        if (llama_vocab_is_eog(l->vocab, t)) { end = 0; break; }
        char piece[256];
        int k = llama_token_to_piece(l->vocab, t, piece, sizeof piece, 0, false);
        if (k < 0) { end = -1; break; }
        done->output++;
        // read back before it is told, so what was told is always what the model remembers
        if (llama_decode(l->ctx, llama_batch_get_one(&t, 1)) != 0) { end = -1; break; }
        text.append(piece, k);
        if (said(to, piece, k)) { end = 2; break; }
    }
    llama_sampler_free(s);
    if (end < 0 || (end == 2 && !done->output)) {
        ce_llama_forget(l);
    } else {
        l->seen = all + text;
        l->seen_own = own;
        l->seen_own.append(text.size(), 0);
    }
    return end;
}

// The memory of the largest GPU this engine can use, in bytes; 0: none.
unsigned long long ce_gpu_memory(char * name, int cap) {
    if (!g_backends) { llama_backend_init(); g_backends = true; }
    unsigned long long most = 0;
    for (size_t i = 0; i < ggml_backend_dev_count(); i++) {
        ggml_backend_dev_t d = ggml_backend_dev_get(i);
        if (ggml_backend_dev_type(d) != GGML_BACKEND_DEVICE_TYPE_GPU) continue;
        size_t free = 0, total = 0;
        ggml_backend_dev_memory(d, &free, &total);
        if (total <= most) continue;
        most = total;
        if (name && cap > 0) {
            std::strncpy(name, ggml_backend_dev_description(d), cap - 1);
            name[cap - 1] = 0;
        }
    }
    return most;
}

}
