// A Whisper file whose weights have five bits (Q5_1), given to whisper.cpp with eight (Q8_0), made as it is read. Five bits make
// the download small; the processor has to spread them out each time it uses them, and is a third to two fifths slower with them
// (docs/design/dictation.md, Speech engine). It costs some memory, and nothing on the disk.
#include "shim_eight.h"
#include "ggml.h"
#include <algorithm>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <string>
#include <thread>
#include <vector>

namespace {

const ggml_type FIVE = GGML_TYPE_Q5_1, EIGHT = GGML_TYPE_Q8_0;

struct Eight {
    std::ifstream file;
    int threads;
    // bytes of the file not read yet: no room is made for more, whatever a size in it says
    uint64_t left = 0;
    // what was made and not read yet, from `at`
    std::vector<char> made;
    size_t at = 0;
    int tensors = 0;
    // read to its end, or to damage: whisper.cpp is told of an end either way, and takes a file without weights for one
    bool over = false, damaged = false;

    bool take(void * to, size_t n) {
        file.read((char *) to, (std::streamsize) n);
        left -= n;
        return file.gcount() == (std::streamsize) n;
    }
    // copies the next n bytes of the file as they are
    bool copy(size_t n) {
        if (n > left) return false;
        const size_t from = made.size();
        made.resize(from + n);
        return take(made.data() + from, n);
    }
    bool number(int32_t & v) {
        if (!copy(sizeof v)) return false;
        std::memcpy(&v, made.data() + made.size() - sizeof v, sizeof v);
        return true;
    }
    void instead(size_t where, int32_t v) { std::memcpy(made.data() + where, &v, sizeof v); }

    // up to the weights: magic, eleven numbers (the last says the weights' kind), the filters, the words
    bool head() {
        int32_t v = 0, mels = 0, bins = 0, words = 0;
        for (int i = 0; i < 12; ++i) if (!number(v)) return false;
        if (v % GGML_QNT_VERSION_FACTOR != GGML_FTYPE_MOSTLY_Q5_1) return false;
        instead(11 * sizeof v, v - GGML_FTYPE_MOSTLY_Q5_1 + GGML_FTYPE_MOSTLY_Q8_0);
        if (!number(mels) || !number(bins) || mels < 0 || bins < 0 || mels > 1024 || bins > 1 << 16) return false;
        if (!copy(sizeof(float) * mels * bins) || !number(words) || words < 0 || words > 1 << 20) return false;
        for (int i = 0; i < words; ++i) if (!number(v) || v < 0 || v > 1 << 16 || !copy(v)) return false;
        return true;
    }

    // the next tensor: how many dimensions, the name's length, its kind, the dimensions, the name, the weights
    bool tensor() {
        made.clear();
        at = 0;
        int32_t dims = 0, name = 0, kind = 0, ne[4] = { 1, 1, 1, 1 };
        if (!number(dims) || !number(name) || !number(kind)) return false;
        if (dims < 1 || dims > 4 || name < 0 || name > 1 << 16 || kind < 0 || kind >= GGML_TYPE_COUNT) return false;
        int64_t rows = 1;
        for (int i = 0; i < dims; ++i) {
            if (!number(ne[i]) || ne[i] <= 0) return false;
            if (i > 0) rows *= ne[i];
            if (rows * ne[0] > int64_t(1) << 31) return false;
        }
        if (!copy(name)) return false;
        const ggml_type is = (ggml_type) kind;
        if (ggml_blck_size(is) == 0 || ne[0] % ggml_blck_size(is) != 0) return false;
        const size_t row = ggml_row_size(is, ne[0]);
        if (is != FIVE) return copy(row * rows);
        if (uint64_t(row) * rows > left) return false;
        instead(2 * sizeof kind, EIGHT);
        std::vector<char> five(row * rows);
        if (!take(five.data(), five.size())) return false;
        const size_t from = made.size(), wide = ggml_row_size(EIGHT, ne[0]);
        made.resize(from + wide * rows);
        const auto spread = ggml_get_type_traits(FIVE)->to_float;
        const auto some = [&](int64_t first, int64_t end) {
            std::vector<float> one(ne[0]);
            for (int64_t r = first; r < end; ++r) {
                spread(five.data() + row * r, one.data(), ne[0]);
                ggml_quantize_chunk(EIGHT, one.data(), made.data() + from + wide * r, 0, 1, ne[0], nullptr);
            }
        };
        std::vector<std::thread> others;
        const int64_t each = rows / threads + 1;
        for (int64_t first = each; first < rows; first += each) others.emplace_back(some, first, std::min(first + each, rows));
        some(0, std::min(each, rows));
        for (auto & t : others) t.join();
        return true;
    }

    size_t read(char * to, size_t n) {
        size_t done = 0;
        while (done < n) {
            if (at == made.size() && !over) {
                over = left == 0 || !tensor();
                damaged = damaged || (over && (left > 0 || at < made.size() || tensors == 0));
                if (over) made.clear(); else ++tensors;
            }
            if (over) {
                // whisper.cpp asks for the end only after it has read past it, and then counts its tensors
                std::memset(to + done, 0, n - done);
                break;
            }
            const size_t now = std::min(n - done, made.size() - at);
            std::memcpy(to + done, made.data() + at, now);
            at += now;
            done += now;
        }
        return done;
    }
};

} // namespace

whisper_context * ce_whisper_eight(const char * path, whisper_context_params p, int threads, bool & five) {
    Eight e;
    e.threads = std::max(1, std::min(threads, 16));
    e.file.open(std::filesystem::u8path(path), std::ios::binary);
    std::error_code none;
    e.left = std::filesystem::file_size(std::filesystem::u8path(path), none);
    five = e.file && !none && e.head();
    if (!five) return nullptr;
    whisper_model_loader l = {};
    l.context = &e;
    l.read = [](void * e, void * to, size_t n) { return ((Eight *) e)->read((char *) to, n); };
    l.eof = [](void * e) { return ((Eight *) e)->over; };
    l.close = [](void *) {};
    whisper_context * c = whisper_init_with_params(&l, p);
    if (c && e.damaged) {
        whisper_free(c);
        return nullptr;
    }
    return c;
}
