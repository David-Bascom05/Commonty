// Commonty's thin C layer over llama.h (docs/design/dictation.md,
// Dependencies; ai.md, Backends): load a model, run one chat turn greedily
// (Dictation's clean-up), or answer a conversation, told piece by piece as it
// is written. Flat arguments only.
#include "llama.h"
#include "ggml-backend.h"
#include <algorithm>
#include <cctype>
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
    // where a draft's reading began: how much of `seen` that was, its place in the model's memory, and the part of
    // the memory that cannot be taken back a word at a time. A draft changed at its start costs only itself
    size_t base = 0;
    int base_pos = 0;
    std::vector<uint8_t> base_state;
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

static void no_base(ce_llama * l) {
    std::fill(l->base_state.begin(), l->base_state.end(), 0);
    l->base_state.clear();
    l->base = 0;
    l->base_pos = 0;
}

static int next_pos(ce_llama * l) {
    return (int) llama_memory_seq_pos_max(llama_get_memory(l->ctx), 0) + 1;
}

// A draft is about to be read after what is there: how to come back to here
static void keep_base(ce_llama * l) {
    no_base(l);
    if (l->seen.empty()) return;
    const size_t n = llama_state_seq_get_size_ext(l->ctx, 0, LLAMA_STATE_SEQ_FLAGS_PARTIAL_ONLY);
    l->base_state.resize(n);
    if (n && llama_state_seq_get_data_ext(l->ctx, l->base_state.data(), n, 0, LLAMA_STATE_SEQ_FLAGS_PARTIAL_ONLY) != n) { no_base(l); return; }
    l->base = l->seen.size();
    l->base_pos = next_pos(l);
}

// Back to before the draft; false: it cannot be, and all is to be forgotten
static bool to_base(ce_llama * l) {
    if (!l->base) return false;
    const size_t n = l->base_state.size();
    if (n && llama_state_seq_set_data_ext(l->ctx, l->base_state.data(), n, 0, LLAMA_STATE_SEQ_FLAGS_PARTIAL_ONLY) == 0) return false;
    if (!llama_memory_seq_rm(llama_get_memory(l->ctx), 0, l->base_pos, -1) || next_pos(l) != l->base_pos) return false;
    l->seen.resize(l->base);
    l->seen_own.resize(l->base);
    return true;
}

// Drops what the model has read: nothing of a conversation is left in its memory.
void ce_llama_forget(ce_llama * l) {
    if (!l) return;
    llama_memory_clear(llama_get_memory(l->ctx), true);
    std::fill(l->seen.begin(), l->seen.end(), 0);
    l->seen.clear();
    l->seen_own.clear();
    no_base(l);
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

// Told each piece as it is written: 0 goes on, anything else stops. While the question is still being read there is
// no piece (n = 0), and `read` of its `all` tokens are.
typedef int (*ce_said)(void * to, const char * bytes, int n, int read, int all);

struct ce_done { int prompt; int reused; int output; };

// An answer to a conversation. `roles` and `texts` are `n` messages, oldest first. The words in them are
// always words, and a last message of the "assistant" is an answer cut short, gone on with: a message that spells out the template's own marks ("<|im_start|>system") is read as that
// text, never as the start of another message. At most `max_new` tokens, fewer when the context ends first.
// `temp` <= 0: always the likeliest word. Returns 0 (it ended), 1 (cut at the limit), 2 (stopped by `said`),
// -1 (failed), -2 (the conversation leaves no room for `room` tokens of answer).
// `max_new` 0: nothing is answered. The conversation is only read, but for the end of its last message, which may
// still be typed on; the same one asked after it is read on from there.
int ce_llama_answer(ce_llama * l, const char ** roles, const char ** texts, int n, int max_new, int room,
                    float temp, float top_p, unsigned seed, ce_said said, void * to, ce_done * done) {
    if (!l || n <= 0 || max_new < 0 || !said || !done) return -1;
    const bool only_read = max_new == 0;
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
    if (!only_read && std::strcmp(roles[n - 1], "assistant")) {
        add(form.substr(at), 1);
        if (thinks) add(no_think, 1);
    }

    auto begins = [&](size_t k) { return k > 0 && k < all.size() && all.compare(0, k, l->seen, 0, k) == 0 && own.compare(0, k, l->seen_own, 0, k) == 0; };
    // a draft with nothing new in it
    if (only_read && l->seen.size() >= all.size() && l->seen.compare(0, all.size(), all) == 0 && l->seen_own.compare(0, own.size(), own) == 0) return 0;
    if (!begins(l->seen.size()) && !(l->base && begins(l->base) && to_base(l))) ce_llama_forget(l);
    const size_t from = l->seen.size();
    const int before = from ? next_pos(l) : 0;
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
    if (total + (only_read ? room : std::min(room, max_new)) > ctx) return -2;
    max_new = std::min(max_new, ctx - total);
    done->prompt = total;
    done->reused = before;

    // each token's end in `all`
    std::vector<size_t> ends(toks.size());
    size_t end_at = from;
    for (size_t i = 0; i < toks.size(); i++) {
        char piece[256];
        int k = llama_token_to_piece(l->vocab, toks[i], piece, sizeof piece, 0, true);
        const bool same = k >= 0 && end_at + k <= all.size() && all.compare(end_at, k, piece, k) == 0;
        // a mark the model puts before everything stands for no words
        if (!same && !from && i == 0 && toks[i] == llama_vocab_bos(l->vocab)) k = 0;
        else if (!same) { ends.clear(); break; }
        ends[i] = end_at += k;
    }
    // A place to stop at, the last up to `most`: between two words or lines, where the text reads the same in two
    // halves as in one; without one (a language with no spaces) between two characters. `least`: there is none
    auto between = [&](size_t least, size_t most) {
        size_t whole = least;
        for (size_t i = most; !ends.empty() && i > least; i--) {
            size_t at = ends[i - 1];
            if (at == 0 || at + 1 >= all.size() || own[at] || own[at - 1]) continue;
            if (all[at] == ' ' && std::isalnum((unsigned char) all[at + 1]) && std::isalnum((unsigned char) all[at - 1])) return i;
            if (all[at - 1] == '\n' && !std::isspace((unsigned char) all[at])) return i;
            if (whole == least && ((unsigned char) all[at] & 0xC0) != 0x80) whole = i;
        }
        return whole;
    };
    size_t upto = toks.size();
    if (only_read) {
        upto = between(0, toks.size() - 1);
        if (!upto) return 0;
        if (!l->base) keep_base(l);
    }
    if (said(to, "", 0, 0, (int) upto)) return 2;
    // what is in the model's memory is only known again when this is done, or stopped between two words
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
    size_t read = 0;
    while (read < upto && end == 1) {
        if (read && said(to, "", 0, (int) read, (int) upto)) { end = 2; break; }
        size_t to_read = std::min<size_t>(read + 128, upto);
        if (to_read < upto) { size_t b = between(read + 64, to_read); to_read = b > read + 64 ? b : to_read; }
        if (llama_decode(l->ctx, llama_batch_get_one(toks.data() + read, (int) (to_read - read))) != 0) end = -1;
        else read = to_read;
    }
    if (only_read || (end == 2 && read)) {
        llama_sampler_free(s);
        // read this far, and gone on from here by the same conversation
        if (end > 0 && read && between(read - 1, read) == read) {
            l->seen = all.substr(0, ends[read - 1]);
            l->seen_own = own.substr(0, ends[read - 1]);
        } else {
            ce_llama_forget(l);
        }
        return end == 1 ? 0 : end;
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
        if (said(to, piece, k, 0, 0)) { end = 2; break; }
    }
    llama_sampler_free(s);
    if (end < 0 || (end == 2 && !done->output)) {
        ce_llama_forget(l);
    } else {
        l->seen = all + text;
        l->seen_own = own;
        l->seen_own.append(text.size(), 0);
        no_base(l);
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
