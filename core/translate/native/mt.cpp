// The translator's decoding loop over llama.cpp (docs/design/translator.md,
// Decoding). A program for the benchmark: one JSON request a line in, one
// answer a line out (src/engines/process.rs, translate).
//
// While a person talks, each translation is nearly the one before. So the
// one before is given to the model as a draft and checked in a single batch;
// the model's own choice wins wherever they differ, so the words are exactly
// those of decoding one token at a time (proofs/model/Translate/Draft.lean).
//
//   mt MODEL.gguf [--threads 4] [--gpu-layers 0] [--plain] [--ahead 8] [--sure 0]
//      [--piecewise [--wait 0]]
//
// --plain: no draft, to compare. --ahead: tokens made past the checked draft
// while the person still talks; 0 for no bound. --sure P: also says how many
// bytes at the front were each chosen with a probability of P or more.
// --wait B: added to the score of "nothing more yet" while the person still
// talks: below 0 it speaks sooner, above 0 it is more careful.
#include "llama.h"
#include "nlohmann/json.hpp"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <string>
#include <vector>

#pragma GCC diagnostic ignored "-Wdeprecated-declarations" // llama_batch_init, llama_decode

using json = nlohmann::json;
using tokens = std::vector<llama_token>;

// room for each batch's choices is kept beside the model: 0.5 MB a token
static constexpr int BATCH = 64;
static constexpr int CONTEXT = 1024;

static tokens cut(const llama_vocab * vocab, const std::string & s, bool special) {
    tokens out(s.size() + 8);
    int n = llama_tokenize(vocab, s.data(), (int) s.size(), out.data(), (int) out.size(), false, special);
    out.resize(std::max(n, 0));
    return out;
}

static std::string piece(const llama_vocab * vocab, llama_token t) {
    char buf[256];
    int n = llama_token_to_piece(vocab, t, buf, sizeof buf, 0, false);
    return std::string(buf, std::max(n, 0));
}

// the length of the longest prefix of s that is whole UTF-8 characters
static size_t whole(const std::string & s) {
    size_t i = s.size();
    for (int back = 1; back <= 4 && back <= (int) s.size(); back++) {
        unsigned char c = s[s.size() - back];
        if ((c & 0xC0) == 0x80) continue;
        int need = c < 0x80 ? 1 : c >= 0xF0 ? 4 : c >= 0xE0 ? 3 : 2;
        if (need > back) i = s.size() - back;
        break;
    }
    return i;
}

// the likeliest token and its probability
struct Choice {
    llama_token token;
    float p;
};

static Choice best(const float * l, int n, bool with_p, llama_token stop, float wait) {
    int at = (int) (std::max_element(l, l + n) - l);
    if (wait > 0 && l[stop] + wait > l[at]) at = stop;
    if (wait < 0 && at == stop) {
        const int before = (int) (std::max_element(l, l + stop) - l), after = (int) (std::max_element(l + stop + 1, l + n) - l);
        const int other = l[before] >= l[after] ? before : after;
        if (l[other] > l[stop] + wait) at = other;
    }
    if (!with_p) return {(llama_token) at, 0.0f};
    double sum = 0;
    for (int i = 0; i < n; i++)
        if (l[i] > l[at] - 14.0f) sum += std::exp((double) (l[i] - l[at]));
    return {(llama_token) at, (float) (1.0 / sum)};
}

// A model taught to translate while the words still come (--piecewise): one
// conversation, a turn for each new piece of the source, answered with what
// can now be said for good. Nothing is read twice, and nothing is a guess to
// be agreed on: all it writes is solid.
struct Pieces {
    static constexpr llama_token OVER = 120008; // after the sentence's last piece
    tokens said;        // the whole conversation so far
    std::string source; // what it was given
    std::string text;   // what it answered
};

struct Engine {
    llama_context * ctx;
    const llama_vocab * vocab;
    llama_batch batch;
    int n_vocab;
    bool probabilities;
    llama_token stop;
    float wait; // for the next choices
    tokens held; // what the KV cache holds, in order

    // Evaluates `all` past what the cache already holds; returns the model's
    // choice after each token from index `first` on.
    std::vector<Choice> eval(const tokens & all, size_t first) {
        size_t keep = 0;
        while (keep < held.size() && keep < all.size() && held[keep] == all[keep]) keep++;
        keep = std::min(keep, first); // the choice after `first` needs its logits
        llama_memory_seq_rm(llama_get_memory(ctx), 0, (llama_pos) keep, -1);
        held.resize(keep);
        std::vector<Choice> choices;
        for (size_t at = keep; at < all.size(); at += BATCH) {
            size_t n = std::min<size_t>(BATCH, all.size() - at);
            batch.n_tokens = (int) n;
            for (size_t i = 0; i < n; i++) {
                batch.token[i] = all[at + i];
                batch.pos[i] = (llama_pos) (at + i);
                batch.n_seq_id[i] = 1;
                batch.seq_id[i][0] = 0;
                batch.logits[i] = at + i >= first;
            }
            if (llama_decode(ctx, batch) != 0) throw std::runtime_error("the model could not go on");
            for (size_t i = 0; i < n; i++) {
                if (at + i < first) continue;
                const float * l = llama_get_logits_ith(ctx, (int) i);
                choices.push_back(best(l, n_vocab, probabilities, stop, wait));
            }
        }
        held = all;
        return choices;
    }
};

int main(int argc, char ** argv) {
    int threads = 4, gpu = 0, ahead = 8;
    float sure = 0, wait = 0;
    bool plain = false, piecewise = false;
    for (int i = 2; i < argc; i++) {
        if (!strcmp(argv[i], "--plain")) plain = true;
        else if (!strcmp(argv[i], "--piecewise")) piecewise = true;
        else if (!strcmp(argv[i], "--threads") && i + 1 < argc) threads = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--gpu-layers") && i + 1 < argc) gpu = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--sure") && i + 1 < argc) sure = (float) atof(argv[++i]);
        else if (!strcmp(argv[i], "--wait") && i + 1 < argc) wait = (float) atof(argv[++i]);
        else if (!strcmp(argv[i], "--ahead") && i + 1 < argc) ahead = atoi(argv[++i]);
    }
    llama_log_set([](ggml_log_level, const char *, void *) {}, nullptr);
    ggml_backend_load_all();
    auto mp = llama_model_default_params();
    mp.n_gpu_layers = gpu;
    // the GPU has its own copy; what stays on the CPU (the words' rows) is read
    // from the file as it is needed, and can be let go of
    if (gpu > 0) mp.load_mode = LLAMA_LOAD_MODE_MMAP, mp.no_host = true;
    llama_model * model = argc > 1 ? llama_model_load_from_file(argv[1], mp) : nullptr;
    if (!model) { fprintf(stderr, "mt: no model\n"); return 1; }
    auto cp = llama_context_default_params();
    cp.n_ctx = CONTEXT;
    cp.n_batch = cp.n_ubatch = BATCH;
    cp.n_threads = cp.n_threads_batch = threads;
    Engine e;
    e.ctx = llama_init_from_model(model, cp);
    e.vocab = llama_model_get_vocab(model);
    e.n_vocab = llama_vocab_n_tokens(e.vocab);
    e.probabilities = sure > 0;
    e.stop = llama_vocab_eos(e.vocab);
    e.wait = 0;
    e.batch = llama_batch_init(BATCH, 0, 1);

    // So the first requests are not slower: a GPU compiles its programs when a
    // batch of a new size first needs them.
    {
        const tokens word = cut(e.vocab, "你好。", false);
        for (int n : {1, 2, 4, 8, 16, 24, 32, BATCH}) {
            tokens all;
            while ((int) all.size() < n) all.push_back(word[all.size() % word.size()]);
            for (size_t first : {(size_t) 0, all.size() - 1}) {
                e.eval(all, first);
                e.eval({}, 0);
            }
        }
    }
    std::cout << json{{"ready", true}}.dump() << std::endl;

    std::string line, before;
    Pieces pieces;
    while (std::getline(std::cin, line)) {
        try {
            json q = json::parse(line);
            const std::string source = q.at("source"), committed = q.at("committed");
            const bool last = q.value("last", true);
            e.wait = piecewise && !last ? wait : 0;
            if (piecewise) {
                const bool goes_on = !pieces.said.empty() && source.compare(0, pieces.source.size(), pieces.source) == 0 && committed == pieces.text;
                if (!goes_on) {
                    // a new sentence, or its words were corrected: from the
                    // start, in one piece, with what has been said already
                    pieces = {};
                    pieces.said = cut(e.vocab, std::string("<｜hy_begin▁of▁sentence｜><｜hy_User｜>") + (q.at("to") == "en"
                        ? "将以下陆续说出的话同步翻译为英语，每次只输出已能确定的新译文：\n\n"
                        : "将以下陆续说出的话同步翻译为中文，每次只输出已能确定的新译文：\n\n"), true);
                } else {
                    for (llama_token t : cut(e.vocab, "<｜hy_User｜>", true)) pieces.said.push_back(t);
                }
                for (llama_token t : cut(e.vocab, source.substr(pieces.source.size()), false)) pieces.said.push_back(t);
                if (last) pieces.said.push_back(Pieces::OVER);
                for (llama_token t : cut(e.vocab, "<｜hy_Assistant｜>", true)) pieces.said.push_back(t);
                if (!goes_on) for (llama_token t : cut(e.vocab, committed, false)) pieces.said.push_back(t);
                if (pieces.said.size() + 64 > CONTEXT) throw std::runtime_error("longer than the context");
                pieces.source = source;
                std::string text = committed;
                int made = 0;
                const size_t most = 24 + 3 * source.size();
                Choice next = e.eval(pieces.said, pieces.said.size() - 1).back();
                while (!llama_vocab_is_eog(e.vocab, next.token) && made < (int) most && pieces.said.size() + 1 < CONTEXT) {
                    text += piece(e.vocab, next.token);
                    pieces.said.push_back(next.token);
                    made++;
                    next = e.eval(pieces.said, pieces.said.size() - 1).back();
                }
                pieces.said.push_back(llama_vocab_eos(e.vocab)); // the end of its turn, read with the next piece
                text.resize(whole(text));
                pieces.text = text;
                if (last) pieces = {};
                std::cout << json{{"text", text}, {"checked", 0}, {"made", made}, {"sure", text.size()}}.dump(-1, ' ', false, json::error_handler_t::replace) << std::endl;
                continue;
            }
            // Hy-MT2's template and its model card's request
            const char * ask = q.at("to") == "en"
                ? "将以下文本翻译为英语，注意只需要输出翻译后的结果，不要额外解释：\n\n"
                : "将以下文本翻译为中文，注意只需要输出翻译后的结果，不要额外解释：\n\n";
            tokens all = cut(e.vocab, std::string("<｜hy_begin▁of▁sentence｜><｜hy_User｜>") + ask, true);
            // what was heard is words, never the template's marks
            for (llama_token t : cut(e.vocab, source, false)) all.push_back(t);
            for (llama_token t : cut(e.vocab, "<｜hy_Assistant｜>", true)) all.push_back(t);
            for (llama_token t : cut(e.vocab, committed, false)) all.push_back(t);
            if (all.size() + 64 > CONTEXT) throw std::runtime_error("longer than the context");

            const size_t given = all.size();
            tokens draft;
            if (!plain && before.size() > committed.size() && before.compare(0, committed.size(), committed) == 0)
                draft = cut(e.vocab, before.substr(committed.size()), false);
            for (llama_token t : draft) all.push_back(t);
            if (all.size() + 64 > CONTEXT) all.resize(given), draft.clear();

            std::string text = committed;
            auto choices = e.eval(all, given - 1);
            size_t ok = 0;
            size_t sure_of = committed.size();
            bool steady = sure > 0;
            const auto add = [&](const Choice & c) {
                text += piece(e.vocab, c.token);
                steady = steady && c.p >= sure;
                if (steady) sure_of = text.size();
            };
            while (ok < draft.size() && choices[ok].token == draft[ok]) add(choices[ok++]);
            all.resize(given + ok);
            Choice next = choices[ok];
            const size_t most = 32 + 3 * source.size();
            int made = 0;
            while (!llama_vocab_is_eog(e.vocab, next.token) && all.size() - given < most && all.size() + 1 < CONTEXT) {
                add(next);
                all.push_back(next.token);
                made++;
                // the choice after the last one would be thrown away
                if (!plain && !last && ahead > 0 && made >= ahead) break;
                next = e.eval(all, all.size() - 1).back();
            }
            text.resize(whole(text));
            before = last ? "" : text;
            json a = {{"text", text}, {"checked", (int) ok}, {"made", made}};
            if (sure > 0) a["sure"] = std::min(sure_of, text.size());
            std::cout << a.dump(-1, ' ', false, json::error_handler_t::replace) << std::endl;
        } catch (const std::exception & x) {
            std::cout << json{{"error", x.what()}}.dump() << std::endl;
        }
    }
    llama_batch_free(e.batch);
    llama_free(e.ctx);
    llama_model_free(model);
    return 0;
}
