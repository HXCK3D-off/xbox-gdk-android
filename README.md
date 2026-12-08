# A GDK compatibility layer for Android

An Android host, a Vulkan backend, and a high-level emulation layer for titles
built against the Microsoft GDK for Xbox, grown out of the Android fork of
[VIctory](https://github.com/Marvisak/VIctory). A launcher, a HUD and settings
screens make it an app you can install and drive on the phone; behind them the
CPU half executes the title's own x86-64 code in process, and the GPU half draws
shader programs of the title's own on Vulkan.

It does **not** reach a frame of the title yet, but the GPU half is now driven by
the title's own command stream: its command lists execute on the phone through one
batched submit per frame, and the presented list ends in a draw where it used to
end in a clear (first seen in a 600-second window, 3,103 shows). The pipeline
front is closed — the console's command table is read in its marked edition,
`refused=0`, and no stand-in states are left. The pixel module's addressing is
decoded, and a resolver is staged (`VICTORY_RESOLVE=1`) that lets the painting
stage name its own page instead of the host guessing one; sixteen of the sixteen
pages it names are readable. **That resolver has never run on the device**, and no
frame of the title has been shown: the one capture that looked like a front end was
Android's launcher, and it is withdrawn. What the two halves add up to is still a
black screen on the title's own window, not a menu.

**This repository contains no game files, code or assets.** Shader containers
come from your own dump, on your own device, and only the SPIR-V the translator
derives from them is kept anywhere.

## The GPU half: the title's shaders, on the phone

Verified on a Galaxy S25 Ultra (`SM-S938W`), Android 17 / SDK 37, Adreno 830,
Vulkan 1.3.284, driver 512.800.64, 3120×1440:

| | |
| --- | --- |
| Vulkan device, swap chain, frame loop | 60–62 fps at 3120×1440, `FIFO` present, pipelined cache persisted |
| DXIL → SPIR-V translation | in process, `dxil-spirv` 2.72.1 built into the APK, no PC in the loop |
| The title's shader programs | the 12 sample DXIL programs the build ships all translate; 11 build pipelines and draw |
| Its four-target clear | a four-attachment pass, then sampled back into the frame |
| Descriptor layouts | reflected out of each module's own SPIR-V, bindless and unbounded arrays included |
| Pipeline state | blend, rasterizer, depth, topology and samples translated from the console's D3D12 numbers |
| Textures | upload through a staging buffer, two barriers, a sampler, a reflected set |

The one program that still does not draw is the title's vertex stage. It takes
no vertex attributes at all: it reads `gl_VertexIndex`, `gl_InstanceIndex` and
`gl_BaseVertex`, and fetches its vertices from a `Buffer` SRV, which Vulkan binds
as a uniform texel buffer. The backend can describe and bind that; wiring a
synthetic vertex buffer into a pipeline and drawing it with the title's own
pixel stage is the next step, not a missing capability.

The title's **console** shaders are a different matter, and this is the honest
boundary of the GPU half. They are AMD RDNA 2 (`gfx1013`), and the containers our
captures produce carry no DXIL bitcode at all: the `DXIL` chunk holds an
`XBCH`-compressed native program. Translating them to SPIR-V is a separate step —
an external bake, run as a build step and **not** vendored or linked into the app,
emits `.spv` and the app consumes only the module. §25 of
[docs/bringup-state.md](docs/bringup-state.md) records the recipe, the corpus
numbers, the licence position and the wave64 caveat that comes with it (Adreno is
wave32-only; most of the corpus is wave64).

## The CPU half: FEXCore in process

The title is x86-64 machine code, and an ARM64 phone cannot execute it. The
execution side is [FEX-Emu](https://github.com/FEX-Emu/FEX)'s JIT (MIT), built
without its Linux frontend and run in this process, with the console's platform
supplied by this project instead of by a kernel. It runs today on the same
phone: the PE maps at its preferred base, its imports bind, the guest threads run
concurrently, and the title reaches its own job system.

| | |
| --- | --- |
| x86-64 → ARM64 | FEXCore JIT in process, x86-64 mode, multiblock, 4 KiB pages |
| Guest threads | sixteen created, fifteen running: per-thread TEB and TLS copy, stack, argument page, call/return stack, per-thread signal attribution |
| Windows ABI | import stubs and trampolines, Win64 argument and shadow-space rules, thread create/resume/exit |
| Calls answered | the UCRT (formatting core, the string family including the wide one, heap, time), threads and sync primitives, the Win32 file APIs, DirectStorage's factory and `OpenFile` with per-file objects, the `GameInput` and runtime interface objects |
| Where it sits today | parked: the main thread sits in `WaitForSingleObject(container+0x50)`, held by an unpaired `lock inc` on `container+0x48` whose release idiom never runs; the job system's 249 scheduler records and its 115-entry per-frame view are built, and the collector that would consume them never receives them |
| Not started | `D3D12.X` beyond one configuration call, audio, archive mounts at scale, networking, guest SEH unwinding |

Two things are worth stating plainly because they are easy to misread. The
interface layouts — which slot of which object, which field of which structure —
are derived from the title's own call sites, by reading the code that calls
them; no SDK headers, binaries or documentation are required, used or
distributed. And the threads are genuinely concurrent — it took a real condition
variable to get fifteen of them past a critical-section pile-up — which is why the
remaining wall is a wiring question inside the title's own subsystem code rather
than a missing platform function.

## Progress, by subsystem

Percentages toward the first frame, which is not the same thing as a percentage
of a playable game — the distance from a frame to playable is the part of this
that cannot be estimated yet.

| Subsystem | Where it is |
| --- | --- |
| x86-64 → ARM64 execution | **60%** — JIT in process, title executes; instruction coverage and performance unmeasured |
| Guest ↔ host ABI bridge | **70%** — stubs, trampolines, TLS, threads, shadow space, fault attribution; no SEH unwinding |
| GDK / Win32 emulation on Android | **25%** — the surface listed above; `D3D12.X`, audio, mounts and networking at zero |
| Vulkan backend | **45%** standalone; the title's own command lists now feed it |
| Loader, files, input, audio | **30%** — PE mapping on ARM64 and file I/O through the content source work; input and audio are zero |
| Shader translation (DXIL → SPIR-V) | **0%** of the pipeline path — the translator works on DXIL; the title's console shaders are RDNA 2 and need an external bake |

Overall: **~5% toward the first frame.** The number is low because the two rows
this document used to call the gate — execution and the bridge — are the part
that got done, and the graphics row turned out to be roughly twice the size it
looked from outside. A Vulkan renderer plus an unlisted translation layer is not
one subsystem.

## Status: a proof of concept

This is a proof of concept, published so the GPU-side work is readable and
reusable. It is not a product and it is not on a schedule: it gets worked on
when its author has time, which means there is no roadmap, no support, and no
promise that a given bug gets fixed. Issues and pull requests are welcome, and
they may sit unanswered for a long while. Read it as a worked example of
running a console title's own shaders on a phone, not as a port that is coming.

## Requirements

* An ARM64 Android phone with a Vulkan driver — Adreno 800-series is what this
  was developed and tested against.
* Rust: the toolchain is pinned in `rust-toolchain.toml` with the
  `aarch64-linux-android` target (`rustup toolchain install` picks it up).
* The Android NDK (r27c is what this was built with), the Android SDK with
  build-tools and platform 34+, and a JDK 21.
* `cmake` and `ninja` on `PATH` — the DXIL translator is C++ and CMake builds it.
* `libclang`, because the translator's bindings are generated. `LIBCLANG_PATH`
  pointing at `clang/native` is enough; `scripts/android/env.ps1` finds the one
  Python's `libclang` wheel installs.

## Build

Everything runs from `scripts/build-android.ps1`, which sets the toolchain up,
builds `libvictory_android.so`, stages it beside the manifest and (with
`-Assemble`) packages the APK:

```powershell
# find the toolchain, build, package
.\scripts\build-android.ps1 -Assemble `
    -Ndk  C:\path\to\android-ndk-r27c `
    -Sdk  C:\path\to\sdk `
    -JavaHome C:\path\to\jdk-21

# and install it on the device adb sees
.\scripts\build-android.ps1 -Assemble -Install -Ndk ... -Sdk ... -JavaHome ...

# debug and trace logging in logcat
.\scripts\build-android.ps1 -Assemble -Install -Diagnostics -Ndk ...
```

`-Ndk`, `-Sdk` and `-JavaHome` are optional when `ANDROID_NDK_HOME`,
`ANDROID_HOME` and `JAVA_HOME` already point at them. `scripts/build-android.sh`
is the same flow on a POSIX host. The script stages the JNI library and then runs
Gradle for the APK: `android/` is a small Java project — a launcher, a native
activity subclass, a HUD overlay service and a settings screen — whose only native
code is the library the script builds. There is nothing to assemble by hand.

To build the library alone, without the APK:

```powershell
.\scripts\build-android.ps1 -Ndk ... -Sdk ... -JavaHome ...
```

The loader itself — the PE mapper, the FEXCore host, the emulation surface and
every `GDK_*` diagnostic — is developed outside this repository, and so is the
device harness. A byte-for-byte backup of that uncommitted work, with hashes, is
kept at `~/.capy/drive/captain-captain/handoffs/xbox-port-runtime/`; the same
location is named in [docs/bringup-state.md](docs/bringup-state.md).

## Install and run

```bash
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n com.victory.android/.LauncherActivity
adb logcat -s victory:V
```

The app is `com.victory.android`, and the launcher is what the home screen
starts: it writes the two files the loader reads (`files/victory/loader.env` and
`files/victory/launcher.properties`), exports the last run's log, and starts the
title with its own **Play** button. `GameActivity` — a `NativeActivity`
subclass, where `libvictory_android.so`'s `android_main` runs — is deliberately
not exported, so `am start` cannot reach it; the launcher is the way in.

Dropping shader containers in is optional — without them the host draws the
shader it ships — but it is the point of the exercise:

```bash
# one shader container per program, from your own dump
adb shell run-as com.victory.android mkdir -p files/victory/shaders

# a pixel stage, given as any .dxil container the translator takes
adb shell "run-as com.victory.android sh -c 'cat > files/victory/shaders/title.dxil'" < clear.dxil

# the four-target clear, if you have it
adb shell "run-as com.victory.android sh -c 'cat > files/victory/shaders/title-multi4.dxil'" < multi4.dxil
```

Containers come from `victory translate`, which writes the DXIL it emits for
each of the image's programs:

```powershell
$env:VICTORY_EMIT_DUMP = 'C:\scratch\dxil'
cargo run --release -p victory -- translate <path to your dump's executable> --list
```

The host takes the first container whose interface it can feed and reports the
rest, so a directory of them is fine. Nothing is uploaded anywhere.

## What you should see

Two different things, depending on whether the title is running.

**No title:** a flat fill in the clear colour the sample pixel stage computes,
pulsing slowly, with a brighter patch where the four-target pass's output is
sampled back into the frame. That is not a screenshot of the game: the pixel
shaders are the title's machine code, translated, told only the frame's tint —
which is exactly what they do for the engine's own clears.

**With the title installed and running:** the launcher, then a **black screen** —
the title's own window and swap chain, with the guest executing behind it. That
is the current state of the port, and it is what the launcher's last-run panel
and the log report; the bring-up document says exactly where it stops each night.

If a driver refuses part of the demo, the host stays up and says which part is
off (`the textured draw is off`, `the title's multi-target pass is off`) and
draws what remains.

## Logs from the device

```
victory_android::render: Vulkan device device=Adreno (TM) 830 vendor=Qualcomm vendor_id=0x5143
  device_id=0x44050001 kind=INTEGRATED_GPU api=1.3.284 driver=512.800.64
victory_android::render: swap chain format=R8G8B8A8_UNORM present_mode=FIFO images=4
  extent=3120x1440 transform=ROTATE_90 composite_alpha=INHERIT
victory_dxil: DXIL translated to SPIR-V converter=2.72.1 vertex=257 fragment=373
victory_android::title: the title's shader runs shader=title.dxil stage=Pixel varying=true words=196
victory_android::title: the title's shader runs shader=title-multi4.dxil stage=Pixel varying=true colours=4 words=334
victory_android::render: uploaded a sampleable image format=R8G8B8A8_UNORM extent=256x256 texels=65536
victory_android::render: the textured draw's state comes from a description format=R8G8B8A8_UNORM
  source=SRC_ALPHA destination=ONE_MINUS_SRC_ALPHA cull= topology=TRIANGLE_LIST samples=TYPE_1
victory_android::render: the title's multi-target clear has a pass colours=4 format=R8G8B8A8_UNORM extent=3120x1440
victory_android: Vulkan host ready width=3120 height=1440
victory_android::render: presenting frames=312 fps=62.2 extent=3120x1440 queue=0
```

## Tests

```
cargo test -p victory-gpu --lib vulkan::   25 passed
cargo test -p victory-gpu --lib           382 passed, 2 failed, 34 ignored
cargo test -p xtask                         6 passed
cargo xtask policy --staged                 enforced on every commit
```

The 25 are the backend's: SPIR-V reflection (uniform buffers, image and sampler
pairs, bindless arrays with their lengths, unbounded runtime arrays, texel
buffers), the descriptor union and unbounded cap, and the D3D12 → Vulkan state
translation (every blend factor and operation, all eight comparison functions,
write masks, the front-face flip, integer targets refusing to blend, four
targets becoming four blend attachments).

The two `victory-gpu` failures are `indirect::tests` against the Windows D3D12
host — a subsystem this fork does not touch and cannot reach on Android, which
skip on a machine with no D3D12 adapter. (One `watch` test is order-dependent: it
has failed in a full-suite run and passes alone. Recorded rather than hidden.)
The pipeline-state fixtures the `vulkan::frame` tests use are built in memory, so
a checkout holds no binary test data; see [docs/asset-policy.md](docs/asset-policy.md).

## What is missing

In the order it is being built:

1. **The title's vertex stage in a pipeline.** The descriptor kind exists; what
   remains is a host-supplied texel buffer of synthetic vertices, drawn with the
   title's vertex and pixel stages together.
2. **Descriptor heaps** as the title sees them: one update-after-bind set per
   heap, addressed by the 2^n-slot index its shaders use.
3. **Resource states and barriers** driven by the title's own command stream
   instead of this host's two passes.
4. **The GDK surface the title calls into.** The code runs (see above), so this
   is no longer "get it executing" but "answer what it asks": `D3D12.X` device,
   queue, heap and pipeline calls routed into the Vulkan backend; shader
   programs fed from the title's own command stream; archives mounted at scale;
   audio. [docs/android.md](docs/android.md) works through what that takes. On a
   16 KiB-page device none of it can run at all, because FEXCore needs 4 KiB
   pages.

Everything up to 3 is the GPU half and is where this fork's work started. 4 was
the gate and the gate has moved rather than opened: the title executes, its own
command lists reach the backend and end in a draw, and what stands between that
and a frame is the platform surface it executes
against, with `D3D12.X` — its device model, its memory model, and its shaders —
the largest single piece. Where exactly the title stops, with the
addresses and the refutations that got there, is
[docs/bringup-state.md](docs/bringup-state.md): the resumable record, rewritten
every night.

## Layout

```
apps/victory-android/     the host: NativeActivity, Vulkan surface, frame loop,
                          the shader plan, the textured draw, the offscreen pass
crates/victory-gpu/vulkan backend: pipelines and PSO state, reflection and
                          descriptor layouts, images and texel buffers
crates/victory-dxil/      DXIL → SPIR-V in process (dxil-spirv, built into the APK)
crates/victory-shader/    the console's shader model: DXIL emission and analysis
crates/victory-formats/   the title's container, texture and program formats
crates/victory-hle/       the console's kernel and system API (Windows today)
android/                  the Gradle project that packages the APK and the Java
                          launcher, HUD overlay and settings screens
docs/bringup-state.md     where the bring-up stops today, and what was refuted
docs/android.md           what is built, what each missing layer takes, and why
scripts/android/          toolchain discovery for the NDK/SDK/JDK builds
```

The loader and the device harness are developed outside this tree; a backup of
that uncommitted work is kept at
`~/.capy/drive/captain-captain/handoffs/xbox-port-runtime/`.

## Scope, and what this is not

* It runs titles built against the Microsoft GDK for Xbox, from files **you**
  supply. No game data, code, assets or keys are included, referenced or
  fetched, and none are needed to build or run anything here.
* No SDK material is used or distributed. Interface layouts, structure fields
  and enum values are established by reading the title's own calls at its
  import and virtual-call boundaries, and are written down as our own
  understanding of the contract — not copied from documentation or headers.
* There is no decryption here, and no dumping tooling: the layer expects files
  that are already readable on your device, and offers no path to making them
  so.
* It is not affiliated with, endorsed by, or connected to the platform vendor,
  and it is not a way to obtain anything you do not already own.

Contributions that break those four lines are not merged, and `cargo xtask
policy` is the machine that enforces the first one.

## Asset policy

The repository holds only source. `cargo xtask policy` is an allowlist — file
types, size limits, no binary signatures, no smuggled data — and it runs on
every commit through `.githooks/pre-commit` (`cargo xtask install-hooks`). Four
files are recorded exceptions with hashes and reasons, in
[docs/asset-policy.md](docs/asset-policy.md). Game data lives outside the tree,
never in it.

## Licence and lineage

GPL-3.0, the licence of the project this forks; see [LICENSE](LICENSE). A fork
of [VIctory](https://github.com/Marvisak/VIctory) by way of
[VIctory-7900XTX](https://github.com/avatarmanz/VIctory-7900XTX); the fork this
tree was taken from is no longer published. The Android host, the Vulkan
backend and the DXIL translation path are what this fork adds. Not affiliated
with or endorsed by the platform vendor or any title's developer or publisher;
bring your own files.

**The shader translation position.** The title's console shaders are RDNA 2
(`gfx1013`), and the tool that lifts them to SPIR-V is GPL-3.0. It is not
vendored, linked or referenced by this tree: it is run as an **external bake**,
as a separate build step, and only the `.spv` modules it emits are ever taken
into the app. Nothing from that tool is compiled into, or ships with, the APK.
The DXIL translator that *is* built into the APK (`dxil-spirv`) is MIT and is a
different path for a different input.
