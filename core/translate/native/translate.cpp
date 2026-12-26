// The translator inside the app: three C functions over llama.cpp, opened by
// src/native.rs (docs/design/translator.md, Decoding).
//
// While a person talks, each translation is nearly the one before. So the
// one before is given to the model as a draft and checked in a single batch;
// the model's own choice wins wherever they differ, so the words are exactly
// those of decoding one token at a time (proofs/model/Translate/Draft.lean).
#include "ggml-backend.h"
#include "llama.h"

#include <algorithm>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

#define EXPORT extern "C" __attribute__((visibility("default")))

using tokens = std::vector<llama_token>;

// told the translation as far as it is made, while more is still made
using Made = void (*)(void * whom, const char * text, size_t size);

// room for each batch's choices is kept beside the model: 0.5 MB a token
static constexpr int BATCH = 64;
static constexpr int CONTEXT = 1024;
// tokens made past the checked draft while the person still talks: only what
// the next translation repeats can become final
static constexpr int AHEAD = 3;

// the length of the longest prefix of s that is whole UTF-8 characters
static size_t whole(const std::string & s) {
    for (size_t back = 1; back <= 4 && back <= s.size(); back++) {
        const unsigned char c = s[s.size() - back];
        if ((c & 0xC0) == 0x80) continue;
        const size_t need = c < 0x80 ? 1 : c >= 0xF0 ? 4 : c >= 0xE0 ? 3 : 2;
        return need > back ? s.size() - back : s.size();
    }
    return s.size();
}

struct Free {
    void operator()(llama_model * m) const { llama_model_free(m); }
    void operator()(llama_context * c) const { llama_free(c); }
};

struct Translator {
    std::unique_ptr<llama_model, Free> model;
    std::unique_ptr<llama_context, Free> ctx; // goes before the model
    const llama_vocab * vocab = nullptr;
    int n_vocab = 0;
    llama_batch batch{};
    tokens held;        // what the KV cache holds, in order
    std::string before; // the last translation of this line

    ~Translator() { if (batch.token) llama_batch_free(batch); }

    tokens cut(const std::string & s, bool special) const {
        tokens out(s.size() + 8);
        const int n = llama_tokenize(vocab, s.data(), (int) s.size(), out.data(), (int) out.size(), false, special);
        out.resize(std::max(n, 0));
        return out;
    }

    std::string piece(llama_token t) const {
        char buf[256];
        return std::string(buf, std::max(llama_token_to_piece(vocab, t, buf, sizeof buf, 0, false), 0));
    }

    // Evaluates `all` past what the cache already holds; returns the model's
    // choice after each token from index `first` on.
    tokens eval(const tokens & all, size_t first) {
        size_t keep = 0;
        while (keep < held.size() && keep < all.size() && held[keep] == all[keep]) keep++;
        keep = std::min(keep, first); // the choice after `first` needs its scores
        llama_memory_seq_rm(llama_get_memory(ctx.get()), 0, (llama_pos) keep, -1);
        held.resize(keep);
        tokens choices;
        for (size_t at = keep; at < all.size(); at += BATCH) {
            const size_t n = std::min<size_t>(BATCH, all.size() - at);
            batch.n_tokens = (int) n;
            for (size_t i = 0; i < n; i++) {
                batch.token[i] = all[at + i];
                batch.pos[i] = (llama_pos) (at + i);
                batch.n_seq_id[i] = 1;
                batch.seq_id[i][0] = 0;
                batch.logits[i] = at + i >= first;
            }
            if (llama_decode(ctx.get(), batch) != 0) throw std::runtime_error("the model could not go on");
            for (size_t i = 0; i < n; i++) {
                if (at + i < first) continue;
                const float * l = llama_get_logits_ith(ctx.get(), (int) i);
                choices.push_back((llama_token) (std::max_element(l, l + n_vocab) - l));
            }
        }
        held = all;
        return choices;
    }

    std::string translate(const std::string & source, bool to_english, bool brief, const std::string & committed, bool last, Made made_so_far, void * whom) {
        // Hy-MT2's template and its model card's request. The brief one is in
        // English: asked in Chinese, it left some of the Chinese as it was
        const char * ask = brief ? (to_english ? "Translate the following speech into English in as few words as possible, keeping every fact, without additional explanation.\n\n"
                                               : "Translate the following speech into Chinese in as few words as possible, keeping every fact, without additional explanation.\n\n")
                         : to_english ? "将以下文本翻译为英语，注意只需要输出翻译后的结果，不要额外解释：\n\n"
                                      : "将以下文本翻译为中文，注意只需要输出翻译后的结果，不要额外解释：\n\n";
        tokens all = cut(std::string("<｜hy_begin▁of▁sentence｜><｜hy_User｜>") + ask, true);
        const auto add = [&](const tokens & more) { all.insert(all.end(), more.begin(), more.end()); };
        // what was heard is words, never the template's marks
        add(cut(source, false));
        add(cut("<｜hy_Assistant｜>", true));
        add(cut(committed, false));
        const size_t given = all.size();
        if (given + 64 > CONTEXT) throw std::runtime_error("the line is longer than the model's memory");
        tokens draft;
        if (before.size() > committed.size() && before.compare(0, committed.size(), committed) == 0) draft = cut(before.substr(committed.size()), false);
        if (given + draft.size() + 64 > CONTEXT) draft.clear();
        add(draft);

        std::string text = committed;
        const tokens choices = eval(all, given - 1);
        size_t ok = 0;
        while (ok < draft.size() && choices[ok] == draft[ok]) text += piece(choices[ok++]);
        all.resize(given + ok);
        llama_token next = choices[ok];
        const size_t most = 32 + 3 * source.size();
        // the draft is checked and the choice after it known: nearly all that
        // becomes final is in there, and need not wait for the tokens after it
        const auto tell = [&] {
            if (llama_vocab_is_eog(vocab, next)) return;
            const std::string now = text + piece(next);
            made_so_far(whom, now.data(), whole(now));
        };
        tell();
        for (int made = 1; !llama_vocab_is_eog(vocab, next) && all.size() - given < most && all.size() + 1 < CONTEXT; made++) {
            text += piece(next);
            all.push_back(next);
            // the choice after the last one would be thrown away
            if (!last && made >= AHEAD) break;
            next = eval(all, all.size() - 1).back();
            // the line is over: each word is final as it is made
            if (last) tell();
        }
        text.resize(whole(text));
        before = last ? "" : text;
        return text;
    }
};

// `s` into `out`, cut to its room and ended with a zero; its length
static int give(const std::string & s, char * out, size_t room) {
    const size_t n = std::min(s.size(), room - 1);
    memcpy(out, s.data(), n);
    out[n] = 0;
    return (int) n;
}

// Reads the model onto the GPU. `cache`: a file for the GPU's compiled
// programs, so only the first start is slow. Null on failure, and `error`
// says why; an empty `error`: this device has no GPU for it.
EXPORT Translator * commonty_translate_open(const char * path, const char * cache, char * error, size_t room) {
    give("", error, room);
    try {
        setenv("GGML_VK_COMMONTY", "3", 1); // the weights' layout (ggml/0004)
        if (*cache) setenv("GGML_VK_PIPELINE_CACHE", cache, 1);
        llama_log_set([](ggml_log_level, const char *, void *) {}, nullptr);
        ggml_backend_load_all();
        bool gpu = false;
        for (size_t i = 0; i < ggml_backend_dev_count(); i++) {
            const auto type = ggml_backend_dev_type(ggml_backend_dev_get(i));
            gpu |= type == GGML_BACKEND_DEVICE_TYPE_GPU || type == GGML_BACKEND_DEVICE_TYPE_IGPU;
        }
        if (!gpu) return nullptr;
        auto t = std::make_unique<Translator>();
        auto mp = llama_model_default_params();
        mp.n_gpu_layers = 99;
        // the GPU has its own copy; what stays on the CPU (the words' rows) is
        // read from the file as it is needed, and can be let go of
        mp.load_mode = LLAMA_LOAD_MODE_MMAP;
        mp.no_host = true;
        t->model.reset(llama_model_load_from_file(path, mp));
        if (!t->model) throw std::runtime_error("the model could not be read");
        auto cp = llama_context_default_params();
        cp.n_ctx = CONTEXT;
        cp.n_batch = cp.n_ubatch = BATCH;
        cp.n_threads = cp.n_threads_batch = 2;
        t->ctx.reset(llama_init_from_model(t->model.get(), cp));
        if (!t->ctx) throw std::runtime_error("no room for the model's memory");
        t->vocab = llama_model_get_vocab(t->model.get());
        t->n_vocab = llama_vocab_n_tokens(t->vocab);
        t->batch = llama_batch_init(BATCH, 0, 1);
        // so the first words are not slower: a GPU compiles its programs when
        // a batch of a new size first needs them
        const tokens word = t->cut("你好。", false);
        for (int n : {1, 2, 4, 8, 16, 24, 32, BATCH}) {
            tokens all;
            while ((int) all.size() < n) all.push_back(word[all.size() % word.size()]);
            for (size_t first : {(size_t) 0, all.size() - 1}) t->eval(all, first), t->eval({}, 0);
        }
        return t.release();
    } catch (const std::exception & x) {
        give(x.what(), error, room);
        return nullptr;
    }
}

// A translation of `source` that starts with `committed`, into `out`: its
// length, or -1 and `out` says why. `brief`: in few words. Before it returns, `made` is told how far
// it is: each time a beginning of the translation, whose last word may still
// grow. Not from two threads at once.
EXPORT int commonty_translate_line(Translator * t, const char * source, size_t source_size, int to_english, int brief, const char * committed, size_t committed_size, int last, Made made, void * whom, char * out, size_t room) {
    try {
        return give(t->translate({source, source_size}, to_english, brief, {committed, committed_size}, last, made, whom), out, room);
    } catch (const std::exception & x) {
        t->before.clear();
        t->held.clear();
        llama_memory_clear(llama_get_memory(t->ctx.get()), true);
        give(x.what(), out, room);
        return -1;
    }
}

EXPORT void commonty_translate_close(Translator * t) { delete t; }
