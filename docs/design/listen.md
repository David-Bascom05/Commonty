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

## Where it runs

- **Linux x86-64:** built and checked in Nix (above).
- **Windows x86-64 and the Macs (arm64, x86-64):** `.github/workflows/listen-desktop.yml`, one job each on GitHub's own runners, started by
  hand and only when something in `core/listen` changed (it is in no queue run and no pull request). The same pinned ONNX Runtime commit
  (whose `cmake/deps.txt` pins every dependency by hash, checked as it fetches), the same `operators.config`, the same `listen.cpp`, and
  the same three checks (`native/check_library.py` and `native/abi_test.py`: three exports, the system's own libraries, no network, a
  refusal with a reason). The built library is kept as an artifact for 90 days, named by a hash of what is in `core/listen`, so a current
  library is one that is already there, with ONNX Runtime's licence and notices beside it. **Written without a Windows or a Mac to try it
  on: it has not run.** What could be checked here was: the Windows branch of `listen.cpp` compiles with MinGW, and the checker reads
  output of `dumpbin`, `nm` and `otool`. A check names everything wrong with a library at once, and the two Macs do not stop each other,
  so one run says all it can. It starts by hand and only once it is on main (GitHub offers no other workflow to start).
- A Mac needs macOS 12 for it. On an older one, which the app itself still runs on, the library does not open and Dictation goes without
  words while speaking, as it does where the library is missing.
- `listen.cpp` is one file for all of them: a wide file name where ONNX Runtime wants one on Windows, `__declspec(dllexport)` there, a
  version-script or export list elsewhere.

## The model files

The 8-bit set of core/translate's pack (`pack.json`, hashes below), measured here with our own ONNX Runtime: 6.00 % word errors on 73
LibriSpeech sentences (fp32: 6.17 %), a word written 0.54 s after it was spoken (median), the sentence final 0.09 s after its end.

| file | size | sha256 | source |
|---|---|---|---|
| listen-encoder.onnx | 155,278,641 | `908596dcc137a73b95be908ca55e88caa1b3dbbe8027c171615f4b0609c5eb1e` | `encoder.int8.onnx` |
| listen-decoder.onnx | 11,309,084 | `a1cbc9eac2d5e3fb6617a218c67ad6daaa7f4e0fd225f08b2c22ab0413c8c257` | `decoder.onnx` |
| listen-joiner.onnx | 2,581,422 | `aedb7fa697b2ab43f20499826fff7c997eea7d67db77be97769aeeeb726e63b3` | `joiner.int8.onnx` |
| listen-tokens.txt | 58,806 | `b818a60878b9aae978cbb8ad594acbd403d76d1af2e31ef4197c84e2dbdba27c` | `tokens.txt` |

- **Source.** The release tarball `sherpa-onnx-x-asr-480ms-streaming-zipformer-transducer-zh-en-punct-int8-2026-06-05.tar.bz2` of the sherpa-onnx
  project (github.com/k2-fsa/sherpa-onnx, release `asr-models`), of which huggingface.co/lorneluo/sherpa-onnx-x-asr-480ms-streaming-zipformer-transducer-zh-en-punct-int8-2026-06-05
  (revision `4b86b17a5b96dcf6026a73e2239271faa9d6f5df`) is an unmodified per-file mirror: the four files fetched from it have exactly these hashes. The
  weights are X-ASR zh-en (github.com/Gilgamesh-J/X-ASR; Shanghai Jiao Tong University, Shanghai Innovation Institute, Fudan University,
  Huazhong University of Science and Technology), converted for sherpa-onnx (the encoder and joiner to 8 bits) by the sherpa-onnx project. The
  joiner and the tokens are the same files as in the sherpa-onnx project's other X-ASR release (`...punct-int8-2026-06-03`); the decoder is not
  the authors' file (another hash than their `decoder-480ms.onnx`): sherpa-onnx exported it.
- **Licence.** Apache-2.0: X-ASR's repository and model card say so (`LICENSE`, `license: apache-2.0`), and sherpa-onnx is Apache-2.0. It allows
  keeping and giving the files on, quantised or not. **What it asks:** a copy of the licence with them (`apache-2.0.txt`, which the pack already
  has); to keep the copyright and attribution notices (the authors' and institutions' names above; neither repository has a NOTICE file); and, for
  a file we changed, a prominent notice that we changed it. **We change none of the four:** they are the sherpa-onnx project's files as published,
  so the notice is the pack's `changed` line, which says whose conversion they are ("8 bits, as published for sherpa-onnx"). Quantising them
  ourselves would make them our change to name. No NOTICE text is owed and no trademark is used. **The data it was trained on** (looked up
  2026-12-25): the model card and the repository say "approximately 1 million hours of open-source and collected speech data", and no more. They name
  no recordings and state no licence for them; a technical report is announced and not out. So nobody outside can say whose recordings they were or
  what those people allowed. Apache-2.0 is the authors' own word for the weights, and does not decide it.
