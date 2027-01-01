# Photos: People, as built

The spec is photos.md, "People: the spec". This says what is built of it, what was measured, and what is open.

## The engine: networks that look at a picture

One runner for small networks, in `core/ai/engine`, for People and for whoever else needs one:

- `graph.rs`: what a network is, apart from any file: its steps in ONNX's words, its numbers, its inputs and outputs.
- `onnx.rs`: reads an ONNX file into that. Another format (MediaPipe's `.tflite`) needs a reader like it and
  nothing else.
- `net.rs`: checks a network and runs it. `Net::open(graph, shape, threads, stop)`, then `run(&numbers)`. `shape` makes
  it ready for a picture of another size: the weights stay, and memory and work are bounded anew. `stop` is a flag: set, it
  ends a run under way, which then gives none.
- `native/shim_net.cpp`: the steps as a graph of ggml, the library that is there already, on the processor.

A maker's own file is fetched by its hash and read as it is: nothing is converted or kept by us.

**Steps it knows**: Conv (whole or each channel by itself, strides, padding, dilation), BatchNormalization,
InstanceNormalization, PRelu, Relu, Sigmoid, HardSigmoid, Clip, Softmax, Add, Sub, Mul, Div, Pow (of 2), Sqrt, the five
steps that are a GELU, ReduceSum, ReduceMean, MaxPool, AveragePool, GlobalAveragePool, Resize (up by whole numbers: nearest, or linear by half pixels), ConvTranspose (a kernel as
large as its stride), DepthToSpace, Pad, Reshape, Flatten, Transpose, Concat, Slice, Squeeze, Unsqueeze, Gemm, MatMul (also of
two things made), and sums of shapes. Any other is
refused by its name. A new one goes into `net.rs` (what it takes and makes) and, if ggml must do it, the shim.

**Why convolutions of our own in ggml's graph.** Middle of nine runs, 4-core cloud computer:

| Network | ours, 1 thread | ggml's, 1 thread | ours, 4 threads | ggml's, 4 threads |
| --- | --- | --- | --- | --- |
| SFace, 112 × 112 | 39 ms | 78 ms | 18 ms | 27 ms |
| AuraFace, 112 × 112 | 509 ms | 615 ms | 208 ms | 213 ms |
| FaceDetector-medium, 640 × 640 | 167 ms | 447 ms | 65 ms | 180 ms |
| Face Mesh V2, 256 × 256 | 19 ms | 68 ms | 12 ms | 25 ms |

ggml's are its `ggml_conv_2d_direct` and `ggml_conv_2d_dw_direct`. Since then six kernels are reckoned at once instead of four,
a kernel of one channel in one pass, and no number is looked for by dividing: the processor's time for twenty runs is 0.79 to
0.94 of what it was, the most for large pictures.

**The same answers as ONNX Runtime** for the same input, within a thousandth of the numbers' usual size (a test, on
six makers' files; the two that read text also after a picture of another size).

| Threat | Met by | Test (`tests/net.rs`) |
| --- | --- | --- |
| A file cut short or changed reads past its end or never ends | every length is held against the bytes there | `a_file_cut_short_or_with_bytes_changed_is_refused_or_still_ends` |
| A small file asks for huge memory or endless work | both are summed up before any room is made | `a_file_that_asks_for_too_much_is_refused_before_any_room_is_made` |
| A file brings code, or names another file | only the steps above; functions, graphs inside a step and numbers kept elsewhere are refused | `nothing_in_a_file_is_run_and_nothing_outside_it_is_read` |

**On a phone.** Android's app has this runner (64-bit ARM, and the emulator's x86-64) and the ggml it needs, without
speech and language: `COMMONTY_NETS_ONLY` in `native/CMakeLists.txt`, asked for by `build.rs`. It adds 1.2 MB to the app's
library, 0.5 MB of it packed (a small library with and without it, built as a release is). A TV of 32 bits has
none, and says so. `nix build .#android-nets` builds the tests for the phone with the app's own NDK and Rust and runs them
on its processor by qemu: the four makers' files give the numbers they give on a computer.

An iPhone can take the same way: `build.rs` needs Apple's compiler and system named to CMake there, as `android()` does for
the NDK, and nothing else. Until then it has none, and says so.

**Open**: how fast it is on a real phone (qemu says nothing about that).
