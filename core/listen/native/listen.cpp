// The listener: a streaming zipformer transducer (X-ASR) over ONNX Runtime, for src/listener.rs.
// The same words as sherpa-onnx's greedy search, whose way of using the model this follows
// (github.com/k2-fsa/sherpa-onnx v2.0.4, Apache-2.0; the sound's features as in kaldi-native-fbank).
#include <algorithm>
#include <cfloat>
#include <cmath>
#include <complex>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <memory>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

#include "onnxruntime_cxx_api.h"

namespace {
constexpr int RATE = 16000, SHIFT = 160, FRAME = 400, FFT = 512, MELS = 80;

// 80 log mel energies for each 10 ms, from 25 ms of sound around it
class Features {
    float window[FFT] = {};
    std::complex<float> turn[FFT / 2];
    std::vector<float> bank[MELS];
    int first[MELS] = {};
    std::vector<float> sound;
    int64_t dropped = 0; // samples before `sound`
    int64_t next = 0;    // the next frame

    static float mel(float hz) { return 1127.0f * std::log(1.0f + hz / 700.0f); }

    void fft(std::complex<float> * x) const {
        for (int i = 1, j = 0; i < FFT; i++) {
            int bit = FFT >> 1;
            for (; j & bit; bit >>= 1) j ^= bit;
            j ^= bit;
            if (i < j) std::swap(x[i], x[j]);
        }
        for (int n = 2; n <= FFT; n *= 2)
            for (int i = 0; i < FFT; i += n)
                for (int k = 0; k < n / 2; k++) {
                    const auto a = x[i + k], b = x[i + k + n / 2] * turn[k * (FFT / n)];
                    x[i + k] = a + b;
                    x[i + k + n / 2] = a - b;
                }
    }

  public:
    Features() {
        const double pi = 3.14159265358979323846;
        for (int i = 0; i < FRAME; i++) window[i] = (float) std::pow(0.5 - 0.5 * std::cos(2 * pi * i / (FRAME - 1)), 0.85);
        for (int i = 0; i < FFT / 2; i++) turn[i] = std::polar(1.0f, (float) (-2 * pi * i / FFT));
        const float low = mel(20), step = (mel(RATE / 2 - 400) - low) / (MELS + 1);
        for (int b = 0; b < MELS; b++) {
            const float left = low + b * step, centre = low + (b + 1) * step, right = low + (b + 2) * step;
            for (int i = 0; i < FFT / 2; i++) {
                const float m = mel((float) RATE / FFT * i);
                if (m <= left || m >= right) continue;
                if (bank[b].empty()) first[b] = i;
                bank[b].push_back(m <= centre ? (m - left) / (centre - left) : (right - m) / (right - centre));
            }
        }
    }

    void reset() {
        std::fill(sound.begin(), sound.end(), 0.0f);
        sound.clear();
        dropped = next = 0;
    }
    ~Features() { reset(); }

    void hear(const int16_t * pcm, size_t n) {
        for (size_t i = 0; i < n; i++) sound.push_back(pcm ? pcm[i] / 32768.0f : 0.0f);
    }

    // The next frame, if its sound is here
    bool frame(float * out) {
        const int64_t start = next * SHIFT + SHIFT / 2 - FRAME / 2 - dropped;
        if (start + FRAME > (int64_t) sound.size()) return false;
        std::complex<float> x[FFT] = {};
        float w[FRAME], mean = 0;
        // the first frame begins before the sound: mirrored
        for (int i = 0; i < FRAME; i++) mean += w[i] = sound[start + i < 0 ? -(start + i) - 1 : start + i];
        mean /= FRAME;
        for (float & s : w) s -= mean;
        for (int i = FRAME - 1; i > 0; i--) w[i] -= 0.97f * w[i - 1];
        w[0] -= 0.97f * w[0];
        for (int i = 0; i < FRAME; i++) x[i] = w[i] * window[i];
        fft(x);
        for (int b = 0; b < MELS; b++) {
            float sum = 0;
            for (size_t k = 0; k < bank[b].size(); k++) sum += bank[b][k] * std::norm(x[first[b] + k]);
            out[b] = std::log(std::max(sum, FLT_EPSILON));
        }
        next++;
        if (const int64_t old = next * SHIFT + SHIFT / 2 - FRAME / 2 - dropped; old >= RATE) {
            sound.erase(sound.begin(), sound.begin() + old);
            dropped += old;
        }
        return true;
    }
};

bool between(char32_t c, char32_t a, char32_t b) { return c >= a && c <= b; }
// written without spaces between words
bool unspaced(char32_t c) {
    const bool cjk = between(c, 0x2e80, 0xa4cf) || between(c, 0xf900, 0xfaff) || between(c, 0xfe30, 0xfe4f) || between(c, 0xff65, 0xff9f) || between(c, 0x20000, 0x2ffff);
    return cjk && !between(c, 0x3130, 0x318f);
}
bool mark(char32_t c) {
    return between(c, 0x21, 0x2f) || between(c, 0x3a, 0x40) || between(c, 0x5b, 0x60) || between(c, 0x7b, 0x7e) || between(c, 0x3000, 0x303f) || between(c, 0xff01, 0xff0f) || between(c, 0xff1a, 0xff20) ||
           between(c, 0xff3b, 0xff40) || between(c, 0xff5b, 0xff65);
}

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
// its headers define min and max, which are the standard library's here
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
// ONNX Runtime opens a file on Windows by a wide name; ours come as UTF-8
static std::wstring wide(const char * s) {
    const int n = MultiByteToWideChar(CP_UTF8, 0, s, -1, nullptr, 0);
    std::wstring w(n > 0 ? n - 1 : 0, L'\0');
    if (n > 1) MultiByteToWideChar(CP_UTF8, 0, s, -1, &w[0], n);
    return w;
}
#define LISTEN_FILE(s) wide(s).c_str()
#else
#define LISTEN_FILE(s) (s)
#endif

// One network: its names, its shapes, and its run
struct Net {
    Ort::Session session;
    std::vector<std::string> in, out;
    std::vector<const char *> ins, outs;
    Net(Ort::Env & env, const char * file, const Ort::SessionOptions & o) : session(env, LISTEN_FILE(file), o) {
        Ort::AllocatorWithDefaultOptions a;
        for (size_t i = 0; i < session.GetInputCount(); i++) in.push_back(session.GetInputNameAllocated(i, a).get());
        for (size_t i = 0; i < session.GetOutputCount(); i++) out.push_back(session.GetOutputNameAllocated(i, a).get());
        for (auto & s : in) ins.push_back(s.c_str());
        for (auto & s : out) outs.push_back(s.c_str());
    }
    std::vector<Ort::Value> run(const std::vector<Ort::Value> & x) { return session.Run(Ort::RunOptions{nullptr}, ins.data(), x.data(), x.size(), outs.data(), outs.size()); }
    int number(const char * key) {
        Ort::AllocatorWithDefaultOptions a;
        const auto v = session.GetModelMetadata().LookupCustomMetadataMapAllocated(key, a);
        const int n = v ? atoi(v.get()) : 0;
        if (n <= 0) throw std::runtime_error(std::string("the listener's model does not say its ") + key);
        return n;
    }
};

struct Listener {
    Ort::Env env{ORT_LOGGING_LEVEL_FATAL, "listen"};
    Ort::SessionOptions options;
    std::unique_ptr<Net> encoder, decoder, joiner;
    std::vector<std::string> words;
    int chunk = 0, shift = 0, context = 0, unknown = -1;

    Features features;
    std::vector<float> frames; // those the encoder still needs
    std::vector<Ort::Value> states;
    std::vector<int64_t> said; // the last `context` tokens
    Ort::Value said_out{nullptr};
    char32_t before = 0; // the last character
    bool space = false;  // a space that waits for the next one
    std::string text;

    Listener(const char * enc, const char * dec, const char * join, const char * tokens) {
        // one core, and no memory kept beyond what a step needs
        options.SetIntraOpNumThreads(1);
        options.SetInterOpNumThreads(1);
        encoder = std::make_unique<Net>(env, enc, options);
        decoder = std::make_unique<Net>(env, dec, options);
        joiner = std::make_unique<Net>(env, join, options);
        chunk = encoder->number("T");
        shift = encoder->number("decode_chunk_len");
        context = decoder->number("context_size");
        if (shift > chunk || encoder->in.size() != encoder->out.size() || joiner->in.size() != 2) throw std::runtime_error("not a streaming listener's model");
        std::ifstream f(std::filesystem::u8path(tokens));
        for (std::string line; std::getline(f, line);) {
            const size_t at = line.rfind(' ');
            if (at == std::string::npos) continue;
            const size_t id = std::stoul(line.substr(at + 1));
            if (id >= 1u << 20) throw std::runtime_error("the listener's words are not a list");
            std::string w = line.substr(0, at);
            if (w.rfind("\u2581", 0) == 0) w.replace(0, 3, " ");
            if (w == "<unk>") unknown = (int) id;
            if (w == "<unk>" || w == "<blk>" || w == "<sos/eos>") w.clear();
            if (words.size() <= id) words.resize(id + 1);
            words[id] = w;
        }
        if ((int) words.size() != decoder->number("vocab_size")) throw std::runtime_error("the listener's words are not those of its model");
        begin();
    }

    Ort::Value tensor(const std::vector<int64_t> & shape, bool whole = false) {
        Ort::AllocatorWithDefaultOptions a;
        auto v = whole ? Ort::Value::CreateTensor<int64_t>(a, shape.data(), shape.size()) : Ort::Value::CreateTensor<float>(a, shape.data(), shape.size());
        std::memset(v.GetTensorMutableRawData(), 0, v.GetTensorTypeAndShapeInfo().GetElementCount() * (whole ? sizeof(int64_t) : sizeof(float)));
        return v;
    }

    // A new stream. It is worst at its beginning, so that is a second of silence.
    void begin() {
        features.reset();
        std::fill(frames.begin(), frames.end(), 0.0f);
        frames.clear();
        states.clear();
        for (size_t i = 1; i < encoder->in.size(); i++) {
            const auto type = encoder->session.GetInputTypeInfo(i);
            const auto info = type.GetTensorTypeAndShapeInfo();
            auto shape = info.GetShape();
            for (auto & n : shape) n = n < 0 ? 1 : n; // one voice at a time
            states.push_back(tensor(shape, info.GetElementType() == ONNX_TENSOR_ELEMENT_DATA_TYPE_INT64));
        }
        said.assign(context, -1);
        said.back() = 0;
        say();
        before = 0;
        space = false;
        features.hear(nullptr, RATE);
        decode();
        text.clear();
    }

    void say() {
        std::vector<Ort::Value> x;
        x.push_back(tensor({1, context}, true));
        std::copy(said.begin(), said.end(), x[0].GetTensorMutableData<int64_t>());
        said_out = std::move(decoder->run(x)[0]);
    }

    void write(const std::string & word) {
        for (size_t i = 0; i < word.size();) {
            const unsigned char c = word[i];
            const size_t n = c < 0x80 ? 1 : c < 0xe0 ? 2 : c < 0xf0 ? 3 : 4;
            char32_t u = n == 1 ? c : c & (0xff >> (n + 1));
            for (size_t k = 1; k < n && i + k < word.size(); k++) u = u << 6 | (word[i + k] & 0x3f);
            if (space && !(unspaced(before) && unspaced(u)) && !mark(u)) text += ' ';
            if (space) before = ' ';
            space = u == ' ';
            if (!space) {
                text.append(word, i, n);
                before = u;
            }
            i += n;
        }
    }

    void decode() {
        for (float f[MELS]; features.frame(f);) {
            frames.insert(frames.end(), f, f + MELS);
            // one frame more than it takes, as sherpa-onnx waits for
            if ((int) (frames.size() / MELS) > chunk) step();
        }
    }

    void step() {
        std::vector<Ort::Value> x;
        x.push_back(tensor({1, chunk, MELS}));
        std::copy_n(frames.begin(), (size_t) chunk * MELS, x[0].GetTensorMutableData<float>());
        for (auto & s : states) x.push_back(std::move(s));
        auto y = encoder->run(x);
        states.clear();
        for (size_t i = 1; i < y.size(); i++) states.push_back(std::move(y[i]));
        frames.erase(frames.begin(), frames.begin() + (size_t) shift * MELS);
        const auto shape = y[0].GetTensorTypeAndShapeInfo().GetShape();
        if (shape.size() != 3 || shape[0] != 1) throw std::runtime_error("the listener's model answered in another shape");
        for (int64_t t = 0; t < shape[1]; t++) {
            std::vector<Ort::Value> pair;
            pair.push_back(tensor({1, shape[2]}));
            std::copy_n(y[0].GetTensorData<float>() + t * shape[2], shape[2], pair[0].GetTensorMutableData<float>());
            pair.push_back(std::move(said_out));
            const auto score = joiner->run(pair);
            said_out = std::move(pair[1]);
            const float * p = score[0].GetTensorData<float>();
            const int id = (int) (std::max_element(p, p + words.size()) - p);
            if (id == 0 || id == unknown) continue;
            said.erase(said.begin());
            said.push_back(id);
            write(words[id]);
            say();
        }
    }
};

int tell(char * out, size_t room, const std::string & s) {
    if (s.size() + 1 > room) return -1;
    std::memcpy(out, s.c_str(), s.size() + 1);
    return (int) s.size();
}

template <typename F> int guarded(char * out, size_t room, F f) {
    std::string why;
    try {
        return f();
    } catch (const std::exception & e) {
        why = e.what();
    } catch (...) {
        why = "the listener broke";
    }
    if (room) std::snprintf(out, room, "%s", why.c_str());
    return -1;
}
} // namespace

#ifdef _WIN32
#define API extern "C" __declspec(dllexport)
#else
#define API extern "C" __attribute__((visibility("default")))
#endif

// The model, or null and why in `why`
API void * commonty_listen_open(const char * encoder, const char * decoder, const char * joiner, const char * tokens, char * why, size_t room) {
    Listener * l = nullptr;
    guarded(why, room, [&] { l = new Listener(encoder, decoder, joiner, tokens); return 0; });
    return l;
}

// 16 kHz sound, right after the last; the new words in `out`. Their length, or -1 and why.
// `end`: nothing more comes; what it held back comes out, and the next sound begins afresh.
API int commonty_listen_hear(void * model, const int16_t * pcm, size_t n, int end, char * out, size_t room) {
    Listener & l = *(Listener *) model;
    return guarded(out, room, [&] {
        l.features.hear(pcm, n);
        if (end) l.features.hear(nullptr, RATE * 8 / 10);
        l.decode();
        const std::string text = std::move(l.text);
        l.text.clear();
        if (end) l.begin();
        const int got = tell(out, room, text);
        if (got < 0) throw std::runtime_error("more words than there is room for");
        return got;
    });
}

API void commonty_listen_close(void * model) { delete (Listener *) model; }
