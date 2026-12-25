# Handoff: batch kernels for the Translator on a Pixel 9

**For:** evaluating batches of 8 to 64 tokens of a Q4_K_M model (Hy-MT2-1.8B) quickly on a Tensor G4. Published: stock llama.cpp 36 to 39 tokens/s with a 1B model on its Mali-G715, ExecuTorch 193 to 540.

**The owner's wishes:** ggml changes as patches under `core/translate/native/ggml/`, each kernel tested against ggml's CPU result on random and edge inputs; CPU kernels only where instruction counts show room; shaders are checked for correctness on a software driver, never for speed; write the exact adb runs that time them; no new libraries; at most 3 PRs; the Translator lead (branch `translator`, #410) owns the interfaces.

**Branches, in landing order**

| PR | Branch | Head | Base | State |
| --- | --- | --- | --- | --- |
| #410 (not this work) | `translator` | f4a012d1 | `main` | draft |
| #411 | `translator-kernels` | 85d0f4e3 | `translator` | ready |
| #426 | `translator-kernels-q6` | a2fe54b4 | `translator-kernels` | ready |

The merge queue only merges into `main`: #411 and #426 need #410 to land, or retargeting. No queue label on either. Nothing is unpushed or half done.

**Done** (design doc `docs/design/translator.md`, Batch kernels)
- 0001, GPU: on Arm, cooperative matrices off by default so ggml's int8 shaders run; our own Q4_K/Q6_K shader is opt-in (`GGML_VK_COMMONTY=2`).
- 0002 to 0004, CPU (i8mm): output layer, repacked Q4_K, repacked Q6_K. `GGML_CPU_COMMONTY=0` turns them off.

**Tested:** Nix checks `translate-kernels` (lavapipe) and `translate-kernels-cpu` (421 cases, Arm under qemu), also GCC; broken kernels made them fail; the real model through `mt` gave the same words. All patches build for armv8-a, +dotprod and +i8mm+sve (compile only). The three phone builds work with NDK r27c.

**Not tested:** any speed on any hardware; the adb steps; CI; no security review result was seen.

**Next step:** on a Pixel 9, run "The phone runs" in the design doc. Make GPU setting 2 the Arm default only if runs 2 to 4 beat setting 1 and run 1 passes; drop each CPU kernel that run 5 does not show faster.

**Traps**
- Build a check: `nix build .#checks.x86_64-linux.translate-kernels-cpu -L`. Nix cross builds skip checkPhase, so the emulated test runs in installPhase.
- GCC in strict C11 leaves `vmlaq_f32` unfused: name `vfmaq_f32`.
- `ld --wrap` misses calls inside the defining file, so the CPU hooks sit in the caller's file.
- The llama.cpp source is from the llama-cpp-python 0.3.38 sdist; the standalone ggml CMake also wants a `ggml.pc.in` the sdist lacks (only when building ggml alone).
- lavapipe needs `GGML_VK_VISIBLE_DEVICES=0`. Unpatched ggml fails 64 of 88 GPU cases there with cooperative matrices on.

**Waiting on a decision:** nothing.
