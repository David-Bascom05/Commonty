// Commonty's thin C layer over llama.h (docs/design/dictation.md,
// Dependencies; ai.md, Backends): load a model, run one chat turn greedily
// (Dictation's clean-up), or answer a conversation, told piece by piece as it
// is written. Flat arguments only.
#include "shim_log.h"
#include "llama.h"
#include "shim_dev.h"
#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstring>
#include <new>
#include <string>
#include <vector>

extern "C" {

// What the model holds after reading a conversation's start: its text, whose each byte is, and its memory then.
struct ce_start {
    std::string text, own;
    std::vector<uint8_t> state;
};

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
    // the starts read once for every conversation that has them, the newest last
    std::vector<ce_start> starts;
    // the newest was not given out yet
    bool fresh = false;
    // the fixed beginning of `ce_llama_write`, which the model's memory begins with, and its tokens
    std::string before;
    int before_n = 0;
};

static bool g_backends = false;

ce_llama * ce_llama_open(const char * path, int n_ctx, int n_gpu_layers, int threads) {
    ce_quiet();
    if (!g_backends) { llama_backend_init(); g_backends = true; }
    llama_model_params mp = llama_model_default_params();
    // the strongest graphics device alone, or the processor: with no device named, llama.cpp would take a card's memory
    // and give it work even with no layer on it
    ggml_backend_dev_t gpu = n_gpu_layers > 0 ? ce_pick_gpu(nullptr, nullptr) : nullptr;
    ggml_backend_dev_t only[2] = {gpu, nullptr};
    mp.devices = only;
    mp.n_gpu_layers = gpu ? n_gpu_layers : 0;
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
    ce_llama * l = new (std::nothrow) ce_llama{m, c, s, llama_model_get_vocab(m), {}, {}, {}};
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
    l->before.clear();
    l->before_n = 0;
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

// What an answer is held to. `grammar` (GBNF, its rule "root") is all it can be; none: anything. An
// answer that begins with `choice` makes one right after it, up to a space or a closing bracket: `chose` is told each
// token of it as it is written, and what could have stood there, the likeliest first, with its probability among
// what the grammar allowed. `start`: the first message is the same in many
// conversations, and what the model read of it is kept for the next.
typedef void (*ce_chose)(void * to, const char * wrote, int n, const char ** texts, const float * p);
struct ce_shape { const char * grammar; const char * choice; int start; ce_chose chose; };
static const size_t MOST_STARTS = 2;
static const int MOST_CHOICES = 8;

// Whether what comes next in `text` is part of the choice that begins with `open`
static bool ce_choosing(const std::string & text, const char * open) {
    const size_t n = std::strlen(open);
    return n && text.compare(0, n, open) == 0 && text.find_first_of(" ]", n) == std::string::npos;
}

static std::string ce_piece(const llama_vocab * v, llama_token t) {
    char piece[256];
    int k = llama_token_to_piece(v, t, piece, sizeof piece, 0, false);
    return std::string(piece, k > 0 ? k : 0);
}

// The next token of an answer held to a grammar. The grammar is asked of every token there is only where the
// likeliest is not allowed, or where a choice is made: that is hundredths of a second each time.
static llama_token ce_sample_held(ce_llama * l, llama_sampler * s, llama_sampler * held, bool choice, const ce_shape * shape, void * to) {
    const int n = llama_vocab_n_tokens(l->vocab);
    const float * logits = llama_get_logits_ith(l->ctx, -1);
    std::vector<llama_token_data> all;
    auto fill = [&] {
        all.resize(n);
        for (int i = 0; i < n; i++) all[i] = {i, logits[i], 0.0f};
        return llama_token_data_array{all.data(), all.size(), -1, false};
    };
    llama_token t = LLAMA_TOKEN_NULL;
    if (!choice) {
        llama_token_data_array a = fill();
        llama_sampler_apply(s, &a);
        llama_token_data one{a.data[a.selected].id, 1.0f, 0.0f};
        llama_token_data_array ok{&one, 1, -1, false};
        llama_sampler_apply(held, &ok);
        if (std::isfinite(one.logit)) t = one.id;
    }
    if (t == LLAMA_TOKEN_NULL) {
        llama_token_data_array a = fill();
        llama_sampler_apply(held, &a);
        // only what is allowed goes on: a grammar leaves few of two hundred thousand
        size_t left = 0;
        for (size_t i = 0; i < a.size; i++) if (std::isfinite(all[i].logit)) all[left++] = all[i];
        a = {all.data(), left, -1, false};
        if (!left) return llama_vocab_eot(l->vocab);
        std::vector<llama_token_data> could;
        if (choice) could.assign(all.begin(), all.begin() + left);
        llama_sampler_apply(s, &a);
        t = a.data[a.selected].id;
        if (!could.empty()) {
            std::sort(could.begin(), could.end(), [](const llama_token_data & x, const llama_token_data & y) { return x.logit > y.logit; });
            double sum = 0;
            for (auto & c : could) sum += std::exp((double) c.logit - could[0].logit);
            std::vector<std::string> texts;
            std::vector<const char *> at;
            std::vector<float> p;
            for (size_t i = 0; i < could.size() && i < (size_t) MOST_CHOICES; i++) {
                texts.push_back(ce_piece(l->vocab, could[i].id));
                p.push_back((float) (std::exp((double) could[i].logit - could[0].logit) / sum));
            }
            for (auto & x : texts) at.push_back(x.c_str());
            shape->chose(to, ce_piece(l->vocab, t).c_str(), (int) at.size(), at.data(), p.data());
        }
    }
    llama_sampler_accept(held, t);
    llama_sampler_accept(s, t);
    return t;
}

// An answer to a conversation. `roles` and `texts` are `n` messages, oldest first. The words in them are
// always words, and a last message of the "assistant" is an answer cut short, gone on with: a message that spells out the template's own marks ("<|im_start|>system") is read as that
// text, never as the start of another message. At most `max_new` tokens, fewer when the context ends first.
// `temp` <= 0: always the likeliest word. Returns 0 (it ended), 1 (cut at the limit), 2 (stopped by `said`),
// -1 (failed), -2 (the conversation leaves no room for `room` tokens of answer). `shape` may be null.
// `max_new` 0: nothing is answered. The conversation is only read, but for the end of its last message, which may
// still be typed on; the same one asked after it is read on from there.
int ce_llama_answer(ce_llama * l, const char ** roles, const char ** texts, int n, int max_new, int room,
                    float temp, float top_p, unsigned seed, const ce_shape * shape, ce_said said, void * to, ce_done * done) {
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
    size_t at = 0, start = 0;
    for (int i = 0; i < n; i++) {
        size_t m = form.find(marks[i], at);
        if (m == std::string::npos) return -1;
        add(form.substr(at, m - at), 1);
        // an earlier answer reads as it was written: after the empty think block it was given
        if (thinks && !std::strcmp(roles[i], "assistant")) add(no_think, 1);
        add(texts[i], 0);
        if (i == 0 && n > 1 && shape && shape->start) start = all.size();
        at = m + marks[i].size();
    }
    // the last message an answer: it is written on from there, not answered
    if (!only_read && std::strcmp(roles[n - 1], "assistant")) {
        add(form.substr(at), 1);
        if (thinks) add(no_think, 1);
        if (channels) add(answer, 1);
    }

    auto begins = [&](size_t k) { return k > 0 && k < all.size() && all.compare(0, k, l->seen, 0, k) == 0 && own.compare(0, k, l->seen_own, 0, k) == 0; };
    // a draft with nothing new in it
    if (only_read && l->seen.size() >= all.size() && l->seen.compare(0, all.size(), all) == 0 && l->seen_own.compare(0, own.size(), own) == 0) return 0;
    if (!begins(l->seen.size()) && !(l->base && begins(l->base) && to_base(l))) {
        ce_llama_forget(l);
        for (size_t i = 0; start && i < l->starts.size(); i++) {
            ce_start & k = l->starts[i];
            if (k.text.size() != start || all.compare(0, start, k.text) != 0 || own.compare(0, start, k.own) != 0) continue;
            if (llama_state_seq_set_data(l->ctx, k.state.data(), k.state.size(), 0) == 0) { ce_llama_forget(l); break; }
            l->seen = k.text;
            l->seen_own = k.own;
            std::rotate(l->starts.begin() + i, l->starts.begin() + i + 1, l->starts.end());
            break;
        }
    }
    const size_t from = l->seen.size();
    const int before = from ? next_pos(l) : 0;
    std::vector<llama_token> toks;
    // how many of them are the start's, to be kept once they are read
    size_t of_start = 0;
    for (size_t i = from; i < all.size();) {
        if (i == start) of_start = toks.size();
        size_t j = i;
        while (j < all.size() && own[j] == own[i]) j++;
        std::vector<llama_token> t(j - i + 8);
        int k = llama_tokenize(l->vocab, all.data() + i, (int) (j - i), t.data(), (int) t.size(), i == 0, own[i] == 1);
        if (k < 0) return -1;
        toks.insert(toks.end(), t.begin(), t.begin() + k);
        i = j;
    }
    if (from >= start) of_start = 0;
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
    llama_sampler * held = nullptr;
    if (shape && shape->grammar) {
        held = llama_sampler_init_grammar(l->vocab, shape->grammar, "root");
        if (!held) { llama_sampler_free(s); ce_llama_forget(l); return -1; }
    }
    int end = 1;
    // in short stretches, so Stop is heard while a long question is read
    size_t read = 0;
    while (read < upto && end == 1) {
        if (read && said(to, "", 0, (int) read, (int) upto)) { end = 2; break; }
        size_t to_read = std::min<size_t>(read + 128, upto);
        // the start is read to its very end, where what is held of it is kept
        if (read < of_start && to_read >= of_start) to_read = of_start;
        else if (to_read < upto) { size_t b = between(read + 64, to_read); to_read = b > read + 64 ? b : to_read; }
        if (llama_decode(l->ctx, llama_batch_get_one(toks.data() + read, (int) (to_read - read))) != 0) end = -1;
        else read = to_read;
        if (end == 1 && of_start && read == of_start) {
            ce_start kept{all.substr(0, start), own.substr(0, start), {}};
            kept.state.resize(llama_state_seq_get_size(l->ctx, 0));
            // without it the next is only read from the beginning again
            if (llama_state_seq_get_data(l->ctx, kept.state.data(), kept.state.size(), 0) == kept.state.size()) {
                if (l->starts.size() >= MOST_STARTS) l->starts.erase(l->starts.begin());
                l->starts.push_back(std::move(kept));
                l->fresh = true;
            }
        }
    }
    if (only_read || (end == 2 && read)) {
        llama_sampler_free(s);
        if (held) llama_sampler_free(held);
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
        const bool choice = shape && ce_choosing(text, shape->choice);
        llama_token t = held ? ce_sample_held(l, s, held, choice, shape, to) : llama_sampler_sample(s, l->ctx, -1);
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
    if (held) llama_sampler_free(held);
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

// What a model that is no chat writes after `before`, `words`, `after`, always the likeliest. The two around are ours, with
// the model's own marks; `words` are a person's, and a mark spelled out in them is only words. `before` is the same in many
// calls: the model keeps it, and nothing else, for the next. Its template is not asked: llama.cpp takes Hy-MT2's for another's.
// Returns as `ce_llama_answer`.
int ce_llama_write(ce_llama * l, const char * before, const char * words, int n_words, const char * after, int max_new, ce_said said, void * to) {
    if (!l || !before || !*before || !words || n_words < 0 || !after || max_new <= 0 || !said) return -1;
    auto cut = [&](const char * s, int n, bool marks, std::vector<llama_token> & out) {
        std::vector<llama_token> t(n + 8);
        const int k = llama_tokenize(l->vocab, s, n, t.data(), (int) t.size(), false, marks);
        if (k > 0) out.insert(out.end(), t.begin(), t.begin() + k);
        return k >= 0;
    };
    const auto read = [&](std::vector<llama_token> & t) { return t.empty() || llama_decode(l->ctx, llama_batch_get_one(t.data(), (int) t.size())) == 0; };
    if (l->before != before) {
        ce_llama_forget(l);
        std::vector<llama_token> t;
        if (!cut(before, (int) std::strlen(before), true, t) || (int) t.size() >= (int) llama_n_ctx(l->ctx) || !read(t)) { ce_llama_forget(l); return -1; }
        l->before = before;
        l->before_n = (int) t.size();
    }
    std::vector<llama_token> t;
    if (!cut(words, n_words, false, t) || !cut(after, (int) std::strlen(after), true, t) || t.empty()) return -1;
    const int room = (int) llama_n_ctx(l->ctx) - l->before_n - (int) t.size();
    if (room < 64) return -2;
    max_new = std::min(max_new, room);
    int end = said(to, "", 0, 0, (int) t.size()) ? 2 : read(t) ? 1 : -1;
    for (int i = 0; i < max_new && end == 1; i++) {
        llama_token next = llama_sampler_sample(l->smpl, l->ctx, -1);
        if (llama_vocab_is_eog(l->vocab, next)) { end = 0; break; }
        const std::string piece = ce_piece(l->vocab, next);
        if (said(to, piece.data(), (int) piece.size(), 0, 0)) { end = 2; break; }
        if (llama_decode(l->ctx, llama_batch_get_one(&next, 1)) != 0) end = -1;
    }
    // the words go, `before` stays
    if (end < 0 || !llama_memory_seq_rm(llama_get_memory(l->ctx), 0, l->before_n, -1)) ce_llama_forget(l);
    return end;
}

// The newest start read, once, for `ce_llama_start_give` of the same model opened later: its size, 0 when there is
// none new. Written to `out` when that has room for it.
size_t ce_llama_start_take(ce_llama * l, uint8_t * out, size_t cap) {
    if (!l || !l->fresh || l->starts.empty()) return 0;
    const ce_start & k = l->starts.back();
    const uint64_t n = k.text.size();
    const size_t all = sizeof n + 2 * n + k.state.size();
    if (!out || cap < all) return all;
    std::memcpy(out, &n, sizeof n);
    std::memcpy(out + sizeof n, k.text.data(), n);
    std::memcpy(out + sizeof n + n, k.own.data(), n);
    std::memcpy(out + sizeof n + 2 * n, k.state.data(), k.state.size());
    l->fresh = false;
    return all;
}

void ce_llama_start_give(ce_llama * l, const uint8_t * in, size_t size) {
    uint64_t n = 0;
    if (!l || !in || size < sizeof n) return;
    std::memcpy(&n, in, sizeof n);
    if (n > (size - sizeof n) / 2) return;
    const char * t = (const char *) in + sizeof n;
    if (l->starts.size() >= MOST_STARTS) l->starts.erase(l->starts.begin());
    l->starts.push_back({std::string(t, n), std::string(t + n, n), std::vector<uint8_t>(in + sizeof n + 2 * n, in + size)});
}

// The memory of the graphics card that `ce_pick_gpu` takes, in bytes; 0: none.
unsigned long long ce_gpu_memory(char * name, int cap) {
    ce_quiet();
    if (!g_backends) { llama_backend_init(); g_backends = true; }
    ggml_backend_dev_t d = ce_pick_gpu(nullptr, nullptr);
    if (!d) return 0;
    size_t free = 0, total = 0;
    ggml_backend_dev_memory(d, &free, &total);
    if (name && cap > 0) {
        std::strncpy(name, ggml_backend_dev_description(d), cap - 1);
        name[cap - 1] = 0;
    }
    return total;
}

}
