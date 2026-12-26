#pragma once

// Commonty: every backend is linked in, and nothing is loaded from a folder. What loads them (std::filesystem, which macOS has
// from 10.15 and we run on 10.13) is there only in a build that asks for it
#ifndef GGML_BACKEND_DL
#include <memory>

using dl_handle = void;

struct dl_handle_deleter {
    void operator()(void *) {}
};

using dl_handle_ptr = std::unique_ptr<dl_handle, dl_handle_deleter>;
#else

#ifdef _WIN32
#   define WIN32_LEAN_AND_MEAN
#   ifndef NOMINMAX
#       define NOMINMAX
#   endif
#   include <windows.h>
#   include <winevt.h>
#else
#    include <dlfcn.h>
#    include <unistd.h>
#endif
#include <filesystem>

namespace fs = std::filesystem;

#ifdef _WIN32

using dl_handle = std::remove_pointer_t<HMODULE>;

struct dl_handle_deleter {
    void operator()(HMODULE handle) {
        FreeLibrary(handle);
    }
};

#else

using dl_handle = void;

struct dl_handle_deleter {
    void operator()(void * handle) {
        dlclose(handle);
    }
};

#endif

using dl_handle_ptr = std::unique_ptr<dl_handle, dl_handle_deleter>;

dl_handle * dl_load_library(const fs::path & path);
void * dl_get_sym(dl_handle * handle, const char * name);
const char * dl_error();
#endif

