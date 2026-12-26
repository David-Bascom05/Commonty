# The streaming recogniser (libcommonty_listen)

Words as they are spoken, for Live Translator and Dictation: X-ASR, a streaming transducer, run by ONNX Runtime. One source file,
`core/listen/native/listen.cpp`, which is **the** source of the listener for every app and every system: Translate's branches drop their
own copy (`core/translate/native/listen.cpp`) and build this one for the phone, and nothing else in the repository may have another.
Three functions:
`commonty_listen_open(encoder, decoder, joiner, tokens, why, room)`, `commonty_listen_hear(model, pcm16, n, end, out, room)` and
`commonty_listen_close(model)`. The apps open the library when they need it, so an app built or run without it still starts.

## ONNX Runtime, ours

`core/listen/native/onnxruntime/package.nix` builds ONNX Runtime 1.32.0 from its source at the commit of the release, every dependency
pinned by hash, with telemetry off, the operators of `operators.config` only (the same file as the phone's) and static libraries: the
released files report their use to Microsoft and carry every operator there is. It is the phone's recipe for the computer's own
compiler (a newer one than the phone's, whose warnings in ONNX Runtime's code are not errors here).

## What the check holds to (`nix build .#checks.x86_64-linux.listen`)

- The library exports the three functions and nothing else (a version script), needs only the system's C library, and is not given an
  executable stack.
- It imports nothing that opens a connection or runs another program, and holds no address of a sender of reports (`native/offline.sh`).
- It loads outside Nix: no search path of its own (with Nix's, a program of another C library could not open it) and nothing newer than
  the C library of Ubuntu 24.04, 2.39, where the packages are built (`native/offline.sh`).
- It refuses a file that is not a model and a file that is not there, with a reason (`native/abi_test.py`).

## Size

Linux x86-64: 18.5 MB as installed (17.6 MiB), ONNX Runtime and the C++ library inside it. The models are not in it: they are a download
(the 8-bit set of core/translate's pack: encoder 155 MB, decoder 11 MB, joiner 2.6 MB, tokens 59 KB).

## In the packages

`app/tauri/listen.sh` lays it in `app/tauri/listen`; `app/tauri/tauri.listen.json` puts it into the deb, the rpm and
the AppImage as `/usr/lib/commonty/libcommonty_listen.so`, with ONNX Runtime's licence and its third-party notices beside the app's own.
18.5 MB more in each before packing. `package.yml` and the nightly AppImage do both; `app/clean-linux-video.sh` looks for it in a fresh Ubuntu.

ONNX Runtime is nearly all of its build and takes about an hour on a runner, so it is built once and published: a prerelease `listen-<key>`,
where the key is a hash of the recipe, the flags and the sources (`package.nix`, `listen.cpp`, `exports.map`, `onnxruntime/`).
`app/tauri/listen.json` names the file, its SHA-256 and the key. After a change to any of them, `listen.sh publish <folder>` builds it, writes
both files and prints the command that publishes them; the same source gives the same bytes.

| What could go wrong | What holds it | Test |
|---|---|---|
| another file is served under that address | its SHA-256 is in the commit; the job stops | `test_the_listener_is_taken_by_its_hash_or_built_and_never_another_file` |
| `core/listen` changes and the old file is packed | the key no longer matches: it is built | the same |
| the file is gone or GitHub does not answer | it is built | not tested |

## Where it runs

Built and checked here: Linux x86-64. **Not built yet: Windows and the two Macs.** Their compilers and SDKs are on their own runners,
not in Nix: the recipe above is the Linux one, and the same source and operator list apply; what is missing is the build of ONNX Runtime
there (its CMake supports both) and these checks run on those systems' own tools.
