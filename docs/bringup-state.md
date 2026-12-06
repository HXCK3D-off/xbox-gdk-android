# Bring-up state: the GDK title on Android

This is the resumable record of the Android bring-up. It answers the three
questions a fresh session cannot afford to re-derive: where the title stops, how
to make it stop there again, and what has already been ruled out.
`docs/android.md` describes the port; this file describes the run.

**Device state, before anything else: the phone is off adb and its files are switched.** I rebooted it at
2026-12-05 04:49 UTC to test the device-state hypothesis and it has not come back — authorising adb needs a
human at the screen. window117's cleanup did not run (`EXIT=127`, device not found), so the device's
`loader.env` most likely carries `GDK_IO_CENSUS=15`: **compare `md5sum` against `b5baf1db…` first and, if it
differs, push `loader.env.pristine` (`b5baf1db…`) and `launcher.properties.pristine` (`0f94a8fa…`) before
any run.** The installed APK is the bisect build `20261205T034639Z` (the pre-port loader), not the tree's, so
the gate has to run once before the first device run. The reboot was the right experiment at an unattended
hour and it cost the device until someone unlocks it: **a reboot ends unattended access to this phone.**

**The loader changed at 04:59 UTC and this is why, so an md5 difference is not read as a stray build:**
`GDK_NO_NETCLASS` was **removed** (`loader.cpp` is now `5694f76a…`, down from `0589ad15…`). Its question is
answered — the bisect proved the class routing is not the trap's cause — and it was the single line
XBOX-5's class-port applier anchors on. With it gone the port applies cleanly to the tree's loader with no
hand edits. `GDK_NO_STREAMBUF_INIT` stays; it is still unanswered and still inert.

**Current stop, as of 2026-12-05 04:55 UTC (read this block first; the sections below are the evidence).**
The title now stops **one second after launch** at a deliberate `int3`, rva `0x2237178`, in the constructor
of a 0x28-byte global: it reaches it as `[ctx+0xc] == 0`. The frame is black, the frame loop never starts
(`lists=0`), and the I/O census is `opens=0 reads=0 bytes=0` — an *upstream* move from yesterday's
`0x9dfc19` fault, which at least opened 12 files. All four runs of tonight's batch (build
`20261205T032508Z`) stop the same way, so it is not run-to-run noise (§31). Sections 29-30 are the
morning and afternoon work on `XblInitialize` and the networking surface; 31 is tonight's measurement
and it **withdraws** the claim that answering the connectivity hint stops the poll.

- **The connectivity poll's 132/s was a symptom of parking, not of the answer.** In tonight's four-run
  batch, `XNetworkingGetConnectivityHint` is called **once in every arm** — three runs with the offline
  hint served (`level 1 initialized 1, 1 calls`) and the `GDK_NET_HINT=off` control (`E_NOTIMPL, 1 calls`).
  The control is the disproof: refusing the call does not bring the storm back, because the title parks at
  `0x2237179` about a second in, before the retry loop (§31). The clean A/B is still owed — it needs a
  run that survives the new trap.
- **The title's one-second death is device state, not our code.** A loader built from the pre-port snapshot
  (`57a272ea…`, before the class surface, the `_Init` fix, the census and both switches) traps at the same
  rva on the same device; the app's data survived the reinstall; the phone had been up 75 h. §31 has the
  bisect and the two inert-switch runs that excluded the hint answer, the class routing and `_Init` first.
- **Tonight's stop, rva `0x2237179`.** One past an `int3` at `0x2237178`, reached when `[rsi+0xc] == 0`
  (`0x223716c: mov ecx,[rsi+0xc]; call 0x140006170` → `test ecx,ecx; setne al`; `test al,al; jne`
  skips the trap only when non-zero). The routine is called from `0x2236da9`, inside static
  initialisation: `0x2236d85` allocates 0x28 bytes, `0x2236d9a` constructs, `0x2236da2` stores the
  pointer in a global at `[rip+0x521d0af]`. It deobfuscates a string table (words at rva `0x6194ecb`),
  does `_strnicmp(..., 5)`, and composes a flags word (`and 0x380`, `and 0xf0000`) before the check.
  **What the zero means is unnamed** — a language/locale or capability word that static init has not
  filled is the hypothesis, not a finding.
- **The thirteen characters are an API trace, and `XblInitialize` is in the image, not an import.** 587
  imports, 68 modules, zero `Xbl*`; the in-image `XblInitialize` at rva `0x55ea1b0` has one caller
  (`0x1d4010c`), does its work at `0x55f6360`, then writes its own name into a `std::stringstream` **and
  tests nothing** before returning the work's HRESULT. So the line says the title was inside
  `XblInitialize`; it says nothing about success (§29).
- **The null store at rva `0x55ea74d` was this loader's, and is fixed.** `??0?$basic_streambuf@` zeroed
  `+0x08..+0x28` instead of running MSVC's `_Init()`, so `~basic_stringbuf`'s `_Tidy()` stored through six
  null pointers. `null store` 3–4 per run before, **0** in window96 after. The bridge parks the faulting
  thread, so every earlier run killed the title's Xbl init thread inside `XblInitialize` (§29).
- **The title then asks for the network 132 times a second.** `QueryApiImpl` class
  `37e56907-2f10-41e8-b72f-36edb185331a` / interface `bf2346b2-39af-4658-b5ea-44713c7e83b3` =
  `XNetworkingImpl` as `IXNetworkingImpl2`, slot 15 = `XNetworkingGetConnectivityHint`: **23,830 calls in
  180 s, every one `E_NOTIMPL`** before the fix to the class routing. Answering it truthfully drops the
  count to 1–6, but every run that measured that also parked before its first drain, so the clean
  comparison is still owed (§29). The `off` arm parked too, so the answer is not what parks it.
- **The GDK class surface is named.** XThreadingImpl, XNetworkingImpl (served), XUserImpl, XPackageImpl,
  XPersistentLocalStorageImpl — ids, slot layouts and the `IUnknown`-at-slots-0-2 rule are in
  `handoffs/port-runtime/gdk-class-map.md`, and every unimplemented line now names its class.
- **A new fault sits downstream of the fix**: rva `0x9dfc19`, address `0x109500000001`, on a streaming
  thread with content paths on its stack. Present in every post-fix run, absent from every pre-fix one.
- **`IXNetworkingImpl` is now served from `victory-hle`'s `xnetworking` module** (§30): offline
  answers, port 3074, the security calls and certificate verification `0x800704CF`, the 16-byte
  hint reporting level `None` and `networkInitialized` true. Verified by a source-extracted host
  test (22 checks) and by the gate (`20261204T142412Z` stamped and verified in the APK); **the
  install did not happen — the phone was unplugged.** Next action and the columns to read are
  in §30; the number that matters is whether `bytes` climbs out of 2,163,376.

The bullets that follow were measured up to 10:57 UTC and none of them is withdrawn by the above:

- **The deadlock that used to define the park is closed.** `d3d.Lock` was held by guest thread 4262 inside
  `d3d12.Resource` slot 8 (`loader.cpp:6534`) while FEXCore had it parked in `sigsuspend`, with seven
  threads queued behind it (`word=2`). That handler's guest reads, allocation, copy and `printf` were moved
  out of the critical section; since then **one run in seven parks**, and the parked run has no `d3d.Lock`
  waiter at all (`085126Z`, runs 69–78).
- **The park that remains is on the worker side, not the main thread's.** The main thread waits INFINITE on
  an auto-reset event our own `CreateEventW` made for the title at rva `0x1dece7a` (fd 801/788), from rva
  `0x258dba6`, and **that object has never been signalled** — in rendering runs and parked ones alike, so
  the wait is not what separates the states.
- **It is not a loading screen.** The title's whole I/O for a 180 s run is `opens=12 (0 failed) reads=314
  (0 failed) bytes=2,163,376`, and it is **identical in a rendering run and a parked one** (window79/80).
  Nothing is being loaded, nothing is outstanding, and no read hangs: in this layer a read completes and
  signals its `OVERLAPPED` event inline, so an I/O we owed the title would show as an open with no read
  behind it.
- **In a rendering run the pool is idle too.** Every pool thread made 4–38 HLE calls for the whole run of
  180 s; the main thread made 86,933 and every one of them was `Sleep`; one thread made 16,358 in
  `IDStorageQueue` (last `#3` from rva `0x28c9a0e`, rip stale against `#4`). The 57,000 lists are built in
  guest code between HLE calls, so the import census cannot see who builds them — the sampler's guest-side
  columns are the instrument for that, and that thread is where they point.
- **Two guest faults per run, both named, both the title's.** `signal 11 at address 0x0`, host pc in FEX's
  JIT, **guest rip rva `0x55ea74d`** — the first of six member resets in a report destructor that carries
  `XblInitialize`, one millisecond after the title logs that name. It fires in **every** run, rendering ones
  included, and one run kept building lists nine seconds after it: it is not the separator (section 28);
  and a read of a wild address from
  **rva `0x4fc21f5`**. The third kind, a fault *inside our own* `d3d12.Resource` slot 8 handler
  (`libc + 0xa5b20`, page-aligned address), was ours and is gone: `GuestReadable` asks `mincore`, which
  reports residency and not permission, so a page the title had protected passed the check and faulted
  inside `memcpy`; that read now goes through `GuestRead`/`process_vm_readv` and answers false
  (`095913Z`, window82: two faults, no handler fault, 56,856 lists).
- **The guest-side sampler now answers, and it says the samples are not in the image.** `samples=195`-`199`
  per thread, `longest-run` equal to the sample count, `distinct=2`, and an image-only top list of eight
  addresses with one sample each out of roughly 2,300 taken (window89): the guest threads are executing
  stub code and nothing else for the whole run. This is the instrument section 27 needed and could not
  trust, rebuilt on `CollectTop` (section 28).
- **The parked state's waiters are named one by one.** Main thread: `Sleep` 86,933 times, waiting on fd 153
  (`CreateSemaphore` from rva `0x166245a`) with `0 releases`. Twelve workers: `WaitForSingleObject` on fds
  517-529 (`CreateEventW` from rva `0x1ad0e0f`), timeout INFINITE, every one `0 releases`. No `d3d.Lock`
  waiter in the run. Park frequency today was 4 of 4 runs, against 1 in 7 before: recorded, not explained
  (section 28).
- **The twelve opens are the title's content mounts.** `levels.rpf` 76.2 GB, `audio.rpf` 28.5 GB,
  `movies.rpf` 8.8 GB, `navmeshes.rpf` 6.7 GB, `packs.rpf` 4.8 GB, `anim.rpf` 4.4 GB, `data.rpf` 481 MB,
  `shaders.rpf` 412 MB, `textures.rpf` 193 MB, `common.rpf` 6.6 MB, `script.rpf` 4.4 MB, `appdata0.rpf`
  8,880 bytes — about 130 GB mounted and answered, of which the title read 2.06 MB. A title with its
  archives mounted and two megabytes read has left its loader; nothing is queued behind an I/O.
- **Input is excluded, and the exclusion is now complete rather than partial.** Three doors were checked,
  not one. **Window messages:** `RegisterClassExA` and `CreateWindowExA` are each called once, so a class
  and a window exist, and `PeekMessageA` is called **6 times in 180 s** — but `GetMessage`, `PostMessage`,
  `SendMessage` and `DispatchMessage` are called **zero** times, so nothing posts to that window and nothing
  dispatches what a post would leave. **Keystate:** `GetAsyncKeyState`, `GetKeyboardState` and
  `RegisterRawInputDevices`/`GetRawInputData` — **zero** calls. **GameInput:** the device callback was
  delivered and completed (below) and moved nothing. A synthetic `PostMessage` would have no delivery path,
  so there is no cheaper experiment left in this direction: the title is not waiting for a button.
- **Device slot 62 was the third door to a pipeline state, and it now takes the same path as 67 and 86.**
  The interface id at the static `0x61E06B8` is `{765A30F3-F624-4C6F-A828-ACE948622445}` —
  **`IID_ID3D12PipelineState`** — and slot 62 is called from rva `0x247fe6d` as
  `(device, source, 0, 0, id, out)`: the only difference from the other two doors is which register the id
  arrives in. It was answered `E_NOTIMPL` **2,689 times a run** (fifteen a second, both states) until
  `102900Z`, and now it reaches `pipeline_from_source` like the others. In windows 86 and 87 the refusals
  are **0**, and **none of the three columns the fix predicted moved**: lists 56,502 / 56,576 against
  56,599–56,922 before, `drew=2` per frame unchanged, and the sink still exactly `XblInitialize`. So the
  title was creating states through a door nobody answered and, with the door answered, its frame is the
  same — a fifth story excluded with a mechanism rather than an argument.
  **What is not yet proved, and the next session should fix before reading more into it:** how many of
  those 2,689 became real states. The loader's per-door prints are rate-bounded and doors 67 and 86
  consume the budget first, so the door-62 creations are silent; a per-door counter that is not bounded
  is a ten-line change and it is what turns "refusals stopped" into "states were made".
- **The device callback delivery, for the record.** Firing the registered callback (a 42-byte thunk,
  assembled and disassembled back before being embedded, run as a guest thread with a stub device) showed
  what it needs: at `0x142211d72` it does `call [rax+0x18]`, tests the answer for null and reads
  `[rax+0x20]` — so **slot 3 returns a pointer, and `E_NOTIMPL` became the address `0x80004021`**, a status
  used as an address. Answering slot 3 with null takes the callback's own fallback and it completes.
  Lists 56,599 against 56,599–56,922 before, `draws` unchanged, sink still `XblInitialize`.
- **The registration itself, for the record.** `GameInputCreate` succeeds against our 96-slot stub; the
  title then registers two device callbacks — mask `0x40000` with callback `image+0x2211CC0` from rva
  `0x592586e`, mask `0x10` with callback `image+0x43A11D0` from rva `0x43a10a3` — and **both call sites
  discard the `HRESULT`** (`ret` and `jmp`), which is why refusing them changed nothing. The masks are
  recorded, not named: nothing in the bodies identifies which status bit each one is.
- **Nothing is polled and never completing — and the poll counts are identical in both states.** The
  audit of everything the title polls or retries: `d3d12.Device` slot 62 **2,689** refusals and slot 61
  **43**, in the parked run (window79) and the rendering one (window84) **byte for byte**; 8 fence waits,
  every one completed by the null device on the spot (`0 -> 2`, `2 -> 2`, `0 -> 0`); no query the host
  never resolves. So the gate is not a completion we owe the title: the two states have the same HLE
  traffic and the same completions, and what differs is inside the title's own guest code. Slot 62 is
  called from rva `0x247fe6d` with the interface-id static at `0x61E06B8` and takes the negative-`HRESULT`
  branch every time (`test eax,eax; jns` at `0x247fe70`), which calls an error path and continues — 2,689
  times a run, in both states alike.
- **A false success is gone from the frame path.** `pipeline_from_source` used to answer `S_OK` for a
  584-byte description the host refuses; it now asks the host's own `sniff` and returns `E_INVALIDARG`
  (`075644Z`). The title does not check it: it kept running at the same list rate and said nothing.
- **The title speaks once, and only once.** Its own log contains `XblInitialize` — thirteen characters,
  written milliseconds after the first present and never again (`074658Z`). Do not read that as "still
  initialising": the same run submits 57,000 lists with two draws a frame.
- **Diagnostics available, all inert unless named:** `GDK_RIP_SAMPLE=<ms>` (per-thread RIP, dispatch record,
  wait with named handle, origin and release count, kernel state, `d3d.Lock` holder with line), 
  `GDK_PROBE_ATTACH=1`, `GDK_STRICT_IMPORTS=1`, title-text sink (on by default, first 8 KiB flushed).
- **Never trust one column.** `presenting frames=` is this host's own loop; `rip stale:` means the RIP was
  not re-synced; a dump that ranks and truncates hides the row you need (it hid the lock holder for the
  whole night), and a counter kept at two of five call sites answered "nothing ever signalled this" about
  objects that are signalled constantly.

**How to read a measurement here.** A single number from a new instrument is a hypothesis, and the
cure is a second column crossed with the first. This is not a style note: it is the one mistake this
bring-up made three times. `presenting frames=` read as the title presenting was this host's own
swapchain loop, and the title's number sat beside it on the same line (`lists=`). A guest RIP pinned
to one stub read as "parked forever" was a thread re-entering that stub 1,300 times in 130 s — the wait
count, not the RIP, separated pumping from blocked. And a stream's `_Width`, set with a four-byte store
into an eight-byte field, read as a full value and turned every log line into a multi-gigabyte pad loop.
Before a counter becomes evidence, read it at its increment site and print the column that would
falsify the reading next to it.

## 26. The title stops in two places, and the one it stops in most is a wait at ~14 s (2026-12-04, 07:20 UTC)

**Cold start here.** Build `20261204T065029Z`. Two instruments, both inert unless named, both in
`Probe/loader.cpp`: `GDK_RIP_SAMPLE=<ms>` samples every live guest thread's
`CpuStateFrame::State.rip` (the value FEX stores at every block exit) at `<ms>` intervals, buckets
each sample by (thread, image rva | import stub | page outside), records the kernel's own state for
that thread and the innermost guest return address on its stack, and prints the top buckets every
30 s — the window force-stops the app, so nothing can be printed after the run. `GDK_PROBE_ATTACH=1`
traps the base-of-base constructor `0x258ADC0` (rcx + caller, 32-deep ring) and the attach `0xC95C60`
(system, world, caller), and prints the container's six reads live at every report.

**The title has two boot outcomes on one build, and which one a run gets is the title's choice, not
ours.** The rendering outcome: `lists` climbs 5 → 20 → ~1,200 by frame 1,149 (~17 s), then ~5 a frame.
Measured in `window47` (180 s): **56,209 lists ran against 11,722 host frames at 55.7 fps**, end capture
99.83 % `(0,0,0)` — the same shape as `window43` (55,734 / 11,673 / 55.5). The parked outcome: `lists`
reaches 20 and stops forever while the host keeps presenting black. The box: window44, window45,
**window46 with no diagnostics at all**, and window48 parked; window47 rendered. The control is what
rules the sampler out as the cause of the parked state.

**The numbers on the `presenting` line are the host's own loop.** `render.rs:1398` increments `frames`
after `queue_present` on *our* swapchain; only `lists`/`ran`/`got` on that line are the title's. Reading
`frames=` as the title's presents overstates the title by everything this host drew.

**In the rendering state the title is ticking with an empty scene, and its guest code executes almost
nothing.** From window47's per-thread table at t = 190 s: every thread but one sits in
`WaitForSingleObject` with `rdx = 0xFFFFFFFF` (INFINITE), and the 13–16 % "running" those threads show is
this loader's own 200 µs poll inside that handler (`loader.cpp:9685`), not title work. Across 190 s the
largest image bucket is **2,835 samples (2.2 %) at rva 0x585f3f0**; every other image bucket is a single
sample, and the most distinct (thread, address) buckets any thread visits is 34. One thread is genuinely
busy: **4256, 91 % running, rip in MSVCP140 `sputc`, caller `std::operator<<` rva 0x1b332b0** — a core
spent writing characters that this loader answers with **no answer at all** (`window48`:
`hle: no answer for MSVCP140.dll!?sputc…`, caller `0x724257c1cc`, char `0x20`, 600k calls). So the one
hot guest path is the title's own logging, and it produces nothing here.

**In the parked state the title never reaches that transition.** The main guest thread (id 1, entry rva
`0x56a1ec8` — created outside `GuestThreadMain`, which is why no earlier park dump ever showed it) parks
in `WaitForSingleObject` at ~14 s and never moves again; its longest identical run tracks the sample count
exactly. Thread 4243 is parked from its own start in the `WaitForSingleObject(h, INFINITE)` loop at rva
`0x55e8b00` (caller `0x55e8b2a`); the pool threads are parked in their dispatch loop (caller `0x221c3c2`).
The wait's handle is not recoverable from the frame: `State.gregs[RCX]` at sample time reads
`0x7242f57eee` in every thread, so it is not the syscall-entry register file — a handle needs to be
captured inside the handler, the way `GDK_RIPS` captures rip.

**The container (handoff §7/§8), on the device, in both states.** `0xC95C60` ran **0** times.
`[container+0xB8]` is the private world (`+0xC0 = 1`) and **differs** from `[0x9975388]` (window45:
`0x65ee089c50` vs `0x65ee0834d0`; window47: `0x65ebdfa420` vs `0x65ebdf6fc0`), so the absence-scan's
conclusion holds and its falsifier is negative. The base constructor ran **3** times, all from caller rva
`0x1c8f8c9`, and the container is one of the three. Two divergences from the write-up: `[[c+0xB8]+0x1A94]`
reads **1**, not 0, and `+0x1AB8` reads as u16 **249** with 256 at `+0x1ABA` — the 249-record view, not a
zeroed one. Bitmap word `+0x1870` is 0. The readings are identical in the rendering and the parked run, so
the live set does not track rendering.

**Descriptor indexing is offered and unenabled** (`apps/victory-android/src/render.rs`, printed at init as
`what this device says about descriptor indexing`): `extension_struct=true core_1_2_struct=false
extension=true`, with `runtime_descriptor_array`, `shader_sampled_image_array_non_uniform_indexing`,
`descriptor_binding_partially_bound` and `descriptor_binding_sampled_image_update_after_bind` all true.
BDA stays `false/false/true`. The corpus declares `RuntimeDescriptorArray` in 5,599 of 8,027 modules, so
this is the next wall after the frame loop.

**The title's own log now has a sink, and what it says is nothing but spaces.** `MSVCP140.dll!?sputc`
was answered with a silent zero: the character was dropped and the stream told the write had happened.
It is now a real handler (`Probe/loader.cpp`, `?sputc@?$basic_streambuf` and `?sputn@?$basic_streambuf`)
that appends to `/data/user/0/com.victory.android/files/victory/title/title-text.log` beside the image
and answers the character, which is what the standard promises. One 180 s run (window51, build
`20261204T071240Z`) captured **24,971,264 bytes with exactly one distinct byte: `0x20`.** The caller is
`std::operator<<(ostream&, const char*)` at rva `0x1b33430`, and one pool thread made **18,796,767 HLE
calls** in the window at 84 % running. So the hypothesis that a swallowed error message held the answer
is **refuted by the content**: the title emits no words through this channel, only padding. What remains
is a host cost — a character-at-a-time syscall path worth most of a core — and a question for the next
instrument: capture `CallerAbove(State)` at `sputc`, which names the title function that prints the
banner. `OutputDebugStringA/W` is handled and never called in a run, so there is no second channel.

**The wait handle, captured where the wait is answered.** `State.gregs[RCX]` at sample time is not the
syscall-entry file (it reads the same value in every thread), so the handler records
`(handle, milliseconds, caller)` per guest thread and the report names the handle. Rendering state,
window51: the main thread made **1,300 infinite waits on fd 801 from rva `0x258dba6`** — it is *pumping*
a task queue, not parked; thread 4243 made exactly **one** infinite wait, from rva `0x55e8b2a`, and never
came back; the pool threads wait on their own eventfds with INFINITE timeouts from the pool dispatch
`0x221c3c2`. **Correction to the reading above:** a thread that re-enters the same stub every wake shows
the same sampled rip, so `longest-run = sample count` is *not* evidence of a permanent park. The wait
count is what separates pumping from blocked, and only thread 4243 (and, in the parked state, the five
threads inside the device stub) actually never returns.

**Ruled out, with the evidence.** "The sampler perturbs the title into the parked state" — window46 ran
the same build with no diagnostics and parked (20 lists, 3,341 host frames, 120 s). "`State.rip` is stale
for a running thread" — the parked threads' constant stub rip is explained by this loader's wait never
returning, and the only thread shown running 91 % of the time has a rip in `sputc` with a caller inside
`std::operator<<`, exactly where a text-writing thread belongs. "An empty container world explains the
empty frame" — the container reads identically in the rendering run and the parked one.

## 25. The console shader ISA is RDNA 2 (gfx1013), and the translation is a shipped quantity (2026-12-03, 05:40)

**Cold start here.** The title's console shaders are AMD **RDNA 2 / GFX10.3**, target **`gfx1013`**
(the Scarlett target; PS5's Oberon reports the same one). Not gfx9/GCN, not RDNA3/4, not VLIW.
Both halves of the question are now answered with our own bytes, and the second half is answered
by other projects on *this title's own archive*: translation to SPIR-V is known engineering, not
research — and one of this title's own shaders has now been taken through it to a validated SPIR-V
module on this machine.

**The caveat that has to sit before any promise of a picture.** Adreno is wave32-only and most of
this title's corpus is wave64. Their analysis sorts shaders into tier A (per-lane arithmetic, votes
that only skip lane-masked work, votes on a wave-uniform compare, whole-quad masks — exact at any
subgroup size), tier B (waterfall loops, wave-aggregated atomics, `readlane` of a uniform value —
exact), and **tier C, which is not exact on 32 lanes: a lane count, rank, first-lane index or lane
id reaching an export, a store's data or a branch; `readlane`/`writelane` of varying data; a 32-bit
access to half a lane mask; scalar state defined behind a non-uniform wave-wide vote.** Compute and
mesh can be made exact with `--wave64-emulate`; vertex, pixel and geometry shaders have no partner
half, so a tier-C one stays approximate. Our sample pixel shader issues no wave-wide operation, so
it is tier A and exact — the risk is in the corpus count, not in the method.

**Recipe that turns a shader we captured into code (no device, no run).** Our state dumps
`files/victory/dxil/*-vertex.bin` / `*-pixel.bin` are DXBC containers: `DXBC`, 16-byte hash,
version, size, 7 chunks (`SFI0`, `ISG1`, `OSG1`, `PSV0`, `HASH`, `DXIL`, `PRIV`). The `DXIL` chunk
is an Xbox shader program — `{u32 version, u32 size, 'DXIL', u32 ver, u32 total, u32 count,
'XDAT', {tag, offset, length}[count]}`. Part **tag 13** is an `XBCH` container: `'XBCH'`,
`u32 version`, **compressed length at +8**, **image length at +16**, **zlib from +24**. It
inflates to an `FSSM` image, whose code is `u32@image[192] + 40` up to the last `s_endpgm`
(`00 00 81 bf`). Part tag 7 is a 28-byte `DXIL` stub and tag 18 a 16-byte hash, so **no bitcode
ships**: the native program is the only shader in the container. Reproduce with
`python I:/tmp/x3isa/xbch.py I:/tmp/prog-vertex.bin` (writes `.fssm` and `.code.bin`).

**What the code looks like.** 212 B of vertex code and 52 B of pixel code, both starting
`0300a0bf` = `s_inst_prefetch 0x3`, then scalar setup and descriptor-based constant loads:

```
s_inst_prefetch 0x3
s_mov_b32 s3, 0x11014fac / s_mov_b32 s2, -1 / s_mov_b32 s0, s8
s_or_b32 s1, s9, 0x10000 / v_mov_b32_e32 v1, 0
s_buffer_load_dword s4, s[0:3], 0x0
s_waitcnt vmcnt(7) lgkmcnt(0) / s_cmp_lg_u32 s5, 3 / s_cbranch_scc1 …
```

**The four dense heap blobs are these programs, in full.** With the whole blobs (XBOX-6's
`~/.capy/work/xbox8/blobs/`, build `20261203T044413Z`, each captured three times identical), each
holds **exactly one** `s_endpgm` and is padded to its declared length with `s_code_end`
(`00 00 9f bf`), so the declared 448/512/3904/512 are allocation sizes and the code is
**180 / 276 / 3676 / 264 bytes from +0x24 to the terminator**. Bytes +0x00..+0x17 are a per-blob
prefix and +0x18..+0x23 are identical in all four; **+0x24 is the `s_inst_prefetch 0x3` prologue
word**, which is the same first instruction the two extracted shaders start with. Reading the
code from +0x18 instead starts the stream two instructions early, and those two words happen to
decode as a VOP3 and a VOP2 — the tag collision in miniature.

Walking those regions with a gfx10 tag table consumes **every word** — 35 / 57 / 749 / 44
instructions, **zero unresolved, landing exactly on `s_endpgm` in all four**, each beginning with
`s_inst_prefetch` — over VOP1/VOP2/
VOP3/VOP3P/VINTERP/SMEM/MUBUF/MTBUF/MIMG/EXP/SOP1/SOP2/SOPC/SOPP/SOPK and nothing else. Entry #2
is a pixel shader: four `v_interp_p1_f32` + four `v_interp_p2_f32` + two `v_interp_mov_f32` in
its first third. The other three export (`exp`) and load descriptors, and #8 is a 751-instruction
shader with ten `image_*` ops.

**Tag facts that pin the generation (and that a wrong-generation decoder trips over).** In gfx10,
**VOP3 is tag `110101`** (which was `VINTRP` in gfx6-9) and **VINTERP is tag `110010`** (which
became `VOPD` in RDNA3); SMEM is `111101`, `s_inst_prefetch` is SOPP `0x20` and `s_code_end` is
SOPP `0x1F` — and **both of those SOPP opcodes exist on gfx10.3 and later only**. The title's
code uses all of them.

**The tool the bring-up was pointed at does not fit.** tinygrad at `e042b4d` ships
`runtime/autogen/amd/{rdna3,rdna4,cdna}` only — no gfx10 tables — and `test/amd/disasm.py`
exposes `disasm(inst)` for an already-decoded `Inst`, with no word decoder underneath. Forced over
this code it reads `110101` as RDNA3 `VOP3` and prints `v_nop_e64` with literal operands: a
mis-generation decode, not evidence of RDNA3.

**Translation: known, shipped, and already done on this corpus.** An external
GPL-3.0 RDNA 2 lifter carves all **26,503 RDNA2 shaders out of this title's `shaders.rpf` without
its encrypted table of contents**, unpacks `XBCH`→`FSSM`, disassembles with LLVM `gfx1013`, and
translates **26,503/26,503 into SPIR-V that passes `spirv-val`**, with GPU tests across 30+ driver
stacks. PS5PCEM and KytyPS5 do the same for PS5's gfx1013. What does not exist is an RDNA2→SPIR-V
lifter wired to our pipeline, and their known weak spot is wave64 semantics on 32-wide-subgroup
hardware — which is what an Adreno is.

**Adopting the translation: what it is made of, and the licence.** The pieces are
`shader_carve.py` (DXBC out of `shaders.rpf` with no TOC), `fssm_unpack.py` (`XBCH`→`FSSM`),
`shader_disasm.py` (bytes→`.s`, **needs an `llvm-mc` with the `amdgcn` target**), `shader_ir.py`
(parses the `.s`), `cfg_structure.py`, `lane_masks.py`, `shader_meta.py`, and `rdna2spirv.py`
(the lifter). Their own coverage count over AMD's machine-readable RDNA2 ISA: **1,153
instructions — 436 handled-exact, 408 handled-family, 2 refused, 307 unknown**, with the unknowns
clustered where their corpus does not need them. On our side the integration point is already
built: `crates/victory-gpu/src/vulkan/frame.rs` creates every pipeline from a SPIR-V module,
which today comes from `crates/victory-dxil/src/standin.rs`; adopting a real translator replaces
the *source* of that module, not the Vulkan path. **Licence: that lifter is GPL-3.0.** Vendoring or
linking it into the app makes the derivative GPL; running its scripts as a separate build step
and shipping only the `.spv` keeps our tree out of it, but that is the person's call to make, not
a decision to take by accident. The permissive pieces are the decoder (Xbox2Windows, MIT) and
AMD's own ISA XML (MIT).

**The wave64 caveat, in instruction terms.** Adreno is wave32-only; the title's corpus is
mostly wave64 (23,841 of 26,503 in the lifter's census). Its analysis sorts each shader into
tier A (nothing wave-wide is observed beyond votes that only skip lane-masked work, votes on a
wave-uniform compare, whole-quad masks and per-lane arithmetic — exact at any subgroup size),
tier B (wave-wide idioms that are invariant by construction: waterfall loops, wave-aggregated
atomics, `readfirstlane`/`readlane` of a uniform value — exact), and **tier C, which is not exact
on 32-wide subgroups**: a lane count, rank, first-lane index or lane id that reaches an export,
a store's data or a branch; `readlane`/`writelane` of varying data; a 32-bit access to half of a
lane mask; scalar state defined behind a wave-wide vote and read where that vote did not run.
Compute and mesh shaders can be made exact with their `--wave64-emulate`; **vertex, pixel and
geometry shaders have no partner half, so a tier-C one stays approximate.** Our blob #2 is a
pixel shader with four `v_interp_p1_f32`/`p2` pairs, so it lands in the class where that caveat
bites.

**The one-shader proof ran, locally, with no LLVM and nothing leaving this machine.** The chain
is: `prog-pixel.bin` (container captured from the running title) → `XBCH` part tag 13 → zlib → `FSSM`
→ 52 bytes of code → disassembly → SPIR-V → **validated**. The translator turned out not to need
`llvm-mc` at all: the lifter ships a **pure-Python RDNA2 decoder** (`tools/rdna2_decode.py`, tables
generated from AMD's MIT ISA XML) and a **pure-Python SPIR-V assembler** (`spirv_asm.py`), so
`--assembler python` plus the `python` disassembly backend runs the whole pipeline on Windows.
What our captured pixel shader became:

```
s_inst_prefetch 3 / s_mov_b32 m0, s10
v_interp_mov_f32 v2..v5, p0, attr0.{x,y,z,w}
v_cvt_pkrtz_f16_f32_e32 v0, v2, v3 / v1, v4, v5
exp mrt0 v0, v0, v1, v1 done compr vm
s_endpgm
        ↓  rdna2spirv.py --assembler python --no-float-controls
OpEntryPoint Fragment %main "main" %out_mrt0 %in_attr0 %user_data   (1,747 words, 6,988 B)
```

The module carries a `UserData` UBO read out of the container's signatures, hand-models
`v_cvt_pkrtz_f16_f32` (NaN/Inf selection, shift/or packing), unpacks the halves with
`UnpackHalf2x16` and stores MRT0. **Validated** with naga 30.0.2's SPIR-V frontend and validator
(exit 0, `main:Fragment`), which is not `spirv-val` — spirv-tools is not installed here, so treat
the validation as strong but not the reference one. Two caveats worth keeping: the module needs
`--no-float-controls` because naga's frontend refuses `SignedZeroInfNanPreserve` (a naga gap, not a
module defect — `spirv-val` accepts it), and the gate test the same author asked for,
`s_inst_prefetch 3 / s_mov_b32 s9, 0 / s_endpgm / s_code_end` from **authored** bytes
`0300a0bf 800389be 000081bf 00009fbf`, decodes correctly with zero invalid words — the toolchain
is proven independently of any game data.

**Scaled from one shader to the corpus, on our own archive.** `shader_carve.py` over our
`shaders.rpf` produced **26,503 containers** and no TOC was needed: vs 2,236 / ms 9,282 / ps 12,101 /
gs 195 / cs 2,689, all shader model 6.6, all seven parts — the same census the lifter publishes, from
our dump. A mixed sample of 40: **40/40 containers yielded `XBCH`→`FSSM`→code, 40/40 disassembled
with zero invalid words apart from three listings carrying a 7-word data block after `s_endpgm`,
and 40/40 translated and assembled.** Their own wave64 analysis put **13 of those 40 (32.5%) in
tier C** — the class that is not exact on 32 lanes — which is the number to plan against. Two
limits on the evidence: `spirv-val` is not installed here, so the 40 modules were only parsed by
naga, which refuses two capabilities the corpus uses (`DrawParameters`,
`PhysicalStorageBufferAddresses`) and therefore validates none of them; and a heap blob with no
container is refused outright (`no shader container (signatures, PSV0)`), so the container is the
unit of work, not the blob.

**So the wave64 caveat does not bite this sample, and here is where it does.** This pixel shader
issues no wave-wide operation at all (tier A: per-lane arithmetic, votes that only skip lane-masked
work), so it is exact on Adreno's 32-lane subgroups. A tier-C shader — lane count, rank, first-lane
index or lane id reaching an export, a store's data or a branch; `readlane`/`writelane` of varying
data; a 32-bit access to half a lane mask; scalar state defined behind a non-uniform wave-wide vote
— is where a picture becomes approximate, and that class has to be counted over the corpus before
anyone promises one.

**Unproven, and deliberately so.** Exact *mnemonics* for the blobs (the walk is structural; naming
VOP2/VOP3 ops needs real gfx10 opcode tables, which gfx9-derived enums mis-name — treat
`v_mul_u32_u24_e32`-looking output from `I:/tmp/x3isa/gfx10.py` as placeholder), whether the title
compiled for `gfx1013` or the near-identical `gfx1010`, and what the 0x18-byte per-blob prefix
means. None of those change the ISA answer. Do not commit any of these bytes; recipes and findings
go in notes, never the shader data.

## 24. The submit driver never links anything: `+0x0C` is zero and the predicate slot is the base stub (2026-12-03, 03:10)

**Cold start here.** The park is explained end to end, and the chain is: the title's
one-time bootstrap `0x21B8960` creates the container (`0x5BF0B10`), submits to it
(`0x21B8B20` → driver `0x509B3E0`), and waits on the gate at `container+0x5A0`. Inside the
driver the per-entry *link* is gated on `[container+0x0C] > 0`, and **nothing in the image
writes that field**. The queue is nonetheless collected: 115 of 115 entries pass the filter
and are handed to `0x1400560B0`, whose real submit (`0x4E53470` → `0x4E53880`) calls
**`[entry+0xE8][+0x50]`** on each entry — a 0x68-byte hand-built dispatcher with three
callbacks at `+0x50/+0x58/+0x60`. Every entry's `+0xE8` is null, so no completion is ever
produced and the gate never opens. Three nulls in a row: registry `+0x10`, entry `+0xE8`,
key record `+0x78`.

Read in this order, everything below supports that chain: the driver's exact sequence; the
`+0x58`/`+0x78` answers; three corrections (in-flight marker at `+0x608` not `+0x90`;
`+0x48` is a refcount the driver increments and never decrements; `+0x90` is two 16-bit
fields); the 25-holder classification; run 16's registry and filter measurement; run 17's
entry census and the dispatcher call; what fills `+0xE8`; the nine builder call sites and
their nine callers; and the refutation of section 18's release. The last block is a method
note — read it before writing another offset scan.

Measured across three parked runs — `20261203T030154Z` (`run12.sh`, 45 s), `20261203T034935Z`
(run 16) and `20261203T040301Z` (run 17) — each streaming logcat to `runNN.log` beside the
pulled `container-dump.txt`. Parking reproduced three times.

**Device state for those runs, and two traps.** `stay_on_while_plugged_in = 2` means the
screen stays awake **only while the USB is connected** — anyone who unplugs the cable for a
run and then wonders why the title's surface died should look here first; the display is also
pinned to 1% brightness on purpose, so a black-looking screen is not a hung compositor.
Separately, `alarm.sh` (`…/.capy/work/xbox8/alarm.sh`) sets a real alarm from the phone's own
clock, and it is verified end to end: the intent creates a scheduled `RTC_WAKEUP` under
`com.sec.android.app.clockpackage`, and `next_alarm_formatted` follows it. Two things learned
the hard way — `adb shell` re-splits the command, so a message with spaces becomes `am`'s
package argument (the script now passes one quoted string), and **Samsung's clock ignores
`DISMISS_ALARM` with both `SEARCH_MODE_TIME` and `SEARCH_MODE_LABEL`**: the alarm survives and
the app merely reschedules it. To retire one, turn off its switch in the alarm list; a
disabled alarm is not scheduled at all, which `dumpsys alarm` confirms by showing no
`clockpackage` `RTC_WAKEUP` and by `next_alarm_formatted` reverting to the next real alarm.

**What the driver is.** The submit at `0x21B8B20` takes its object in `rcx`, ends with
`lock inc dword [rsi+0x608]`, `mov rcx,rsi`, `jmp 0x509B3E0`. The `mov rcx,rsi` is the
whole reason the next paragraph can be read container-relative: the driver receives the
same object whose `+0x608` was just incremented, and it is the container
(`[container+0x00] = 0x146186300`, a vtable). `0x509B3E0` is 251 instructions,
`0x509B3E0..0x509B88B`.

**The sequence, in order** (`rsi` = container from `0x509B3FC`):

1. `[+0x1C]` dword. Nonzero jumps to `0x509B707`, which walks a `[+0x20]` array of `+0x1C`
   items, frees each item's `+0xF00/+0xF10/+0xF14/+0xF18` fields, then zeroes `+0x1C`,
   `+0x18` and `[+0x20]`. On the parked container it is 0 and the pass does not run.
2. `[+0x48]` dword. Nonzero jumps to `0x509B6E4`: `lock xadd dword [+0x48], 0x80000000`,
   and when the old value was nonzero it calls `0x1784D0([+0x50])` — the wake — then
   zeroes `+0x48`. The parked container's `+0x48` is 1 and its `+0x50` is `0x31F`, so this
   call fires on every pass.
3. `[+0xB0]` dword: **if zero the function returns immediately.** The container's
   `0xB200007D` keeps it going.
4. `lock inc dword [+0x48]` and `byte [+0xC1] = 1`.
5. `[+0x00]` → vtable; `[vtable+0x38]` compared against `0x509B9B0` and called when equal
   (that callee reads `+0x468` and calls `0x509BAA0` on `+0xD8`). The container's vtable
   slot is exactly `0x509B9B0`.
6. `[+0x00]` → vtable; `rdx = [vtable+0x58]`. When it equals `0x503F490` the call is
   skipped with `eax = 0`, otherwise it calls through it with `rcx = container`.
   **`byte [+0x70] = al`** either way.
7. `[+0x0C]` dword, sign-extended: **if greater than zero, jump to `0x509B672`.**
8. `word [+0x90]`: if zero, return. On the container it is `0x73` = 115.
9. `[+0xB8]` qword into a stack sub-object at `+0x208` (the container's is `+0x650`).
10. 115 iterations: `[+0x88]` array, entry *i* → `0x509B890(container, entry, &vector)`.
11. `call 0x1400560B0(vector, 0, 7, 4)`, then the vector's count `+0x87C = 0` and
    `[+0x880]` is freed.

**`+0x58` is never read as an object field, and `+0x78` is never read at all.** The two
references that looked like they might be those fields are not:

- Step 6 reads `[vtable+0x58]`, not `[container+0x58]`. The container's vtable is
  `0x146186300` (rva `0x6186300`), and its `+0x58` is **`0x503F490` = `xor eax,eax; ret`**,
  the base-class default. The driver tests for that exact value and skips the call, so
  `[container+0x70]` is written 0 — the gate says "no mode enabled" on an object whose
  class never overrode the slot.
- `0x509B8B0` reads `word [container+0x5E]`, the top two bytes of the qword at `+0x58`
  (the container's are `0x000F`), and ANDs it with each entry's `+0xE4`. So `+0x58` *is*
  consulted, as a two-byte mask, never as a dword or a pointer.
- The single `+0x78` in the function is `0x509B6C0`, `mov [r11 + rdi*8 + 0x78], rdx`, where
  `r11 = [container+0x40][index]` and `rdi` is that object's byte count at `+0x72`. It is
  reachable only through step 7, and **the container's `+0x0C` is 0** — so the one
  instruction that links an entry into a consumer's `+0x78` array never executes here.
  Section 18's claim that the container's `+0x78` is unreferenced therefore survives, with
  a better reason: the pass that fills such arrays is dead on this object, not absent from
  the build.

**What that means for the stop.** The container is constructed and submitted to, and its
link list at `+0x0C`/`+0x10` is empty (`+0x10` is NULL as well). Nothing this driver does
can populate the queue, so the completion the main thread waits for cannot be produced by
this path. That is the "constructed but never linked" reading, now stated in the driver's
own instructions rather than inferred from a reference scan.

**Three corrections this read forced.**

- The in-flight marker is **`+0x608`, not `+0x90`.** The container carries a second copy of
  the gate record embedded at `+0x600`: `[+0x600] = 0x140004380`, `+0x608 =
  0x83FEC1AA80000001`, `+0x610 = 0x320`, `+0x618 = 0x65E55C5260` (the key record),
  `+0x620 = container`. That is the park slot's layout at `+0x5A0` shifted by `0x60`, with
  bit 31 of the state dword set. The submit increments `+0x608`; the driver never reads or
  writes it, so the clear has to come from the completion path — the very path step 7
  gates off.
- `+0x90` is two 16-bit fields, not one: `word [+0x90] = 115` (the entry count, which the
  driver reads) and `word [+0x92] = 0x0080` (bit 23 of the dword, which nothing in the
  driver reads). The earlier "+0x90 = 0x800073 = the in-flight bit" reading was wrong about
  both the bit position and which field carries in-flight.
- `+0x48` is a refcount whose contention bit is 31. The driver increments it in step 4 and
  the only writes it makes afterwards are the contention reset in step 2. The parked
  container holds 1, which is the driver's own outstanding count, and no instruction in
  this function decrements it.

**Reference scan, 25 sites, classified** (`container-dump.txt`, ±2 words at each site):
20 heap table entries whose neighbours are small integers and sibling pointers; 2 heap
objects beside image function pointers (`0x6467D091A8`, `0x6467D091E8`); 4 self-links
holding `container+0x650`; 1 the loader's own probe page at `0x150000130`, which copies
`{0x320, key record, vtable}`. **Zero sites in a data section, zero on the stack as sites**
(stack addresses appear only as neighbours). The count moved from 35 to 25 between parks,
which means the table is live and being rewritten — a descriptor table, not fixed wiring.
None of the 25 holds the key record except the loader's own page, and none is positioned
to decrement `+0x68` or call `+0x78`.

**Measured, run 16 (`20261203T034935Z`, 45 s, log 41 MB, dump 9,589 bytes).** The park came
back identical in shape to run 12 — `slot 0x65F0B12140 container 0x65F0B11BA0 +0x0C 0
+0x90 8388723` — and the three questions the driver raised now have numbers:

- **The registry is NULL, not merely empty.** `[+0x10] = 0x0` and `[+0x0C] = 0`. The array
  the two readers iterate was never allocated and the count was never set, which is a
  stronger statement than "the count is zero": there is nothing for it to be a count of.
- **The consumer table exists and is untouched.** `[+0x40] = 0x65F1D01CB0`, sixteen entries
  at stride `0xA8` built by the constructor; the first eight read `id+0xA0 = 0` and
  `count+0x72 = 0`. **None of them is `container+0x5A0`** — the park's slot is not one of
  the objects the linking loop would fill, so the `+0x78` arrays it writes belong to other
  objects and are empty.
- **The filter is not the blocker.** With `gate+0x70 = 0` and `mask+0x5E = 0xF`, **115 of
  115 entries pass** every clause. The driver therefore hands a full vector of 115 entries
  to `0x1400560B0` and the title still parks.

So the stall is not an empty queue: the queue is collected and dispatched, and only the
*link* — registry entry to consumer table entry to `+0x78` slot — never happens, because
the registry that would drive it does not exist.

**The two reads that follow, and why they separate the defects.** `0x1400560B0` (516
instructions, `0x560B0..0x569E1`) consumes **only the vector object** in `rcx`: the count at
`[+0x87C]`, the data at `[+0x880]`, and its own `+0xA88`, `+0xA90`, `+0x66C`, `+0x45C` and
`+0x04`; it takes the spinlock `lock cmpxchg dword [[rcx+0xA90]+0x308], 1` and calls
`0x144E53470` with `(rcx = vector, rdx = &out, r8, r9)`. It **never reads the container's
`+0x0C`/`+0x10` and never touches a `+0x78` list** — the five `+0x10` accesses in it are
`lock inc/dec dword [rcx+0x10]` refcounts on other objects. A null registry therefore does
not stop the dispatch; it only loses the bookkeeping.

`0x21B8960` — the only caller of the factory — is the title's **one-time bootstrap**, and it
takes no arguments: after MSVC's thread-safe static guard (`gs:[0x58]`, `0x455DB8CC`, a
0x20-byte guard object) it runs `call 0x5BF0B10` (create), `mov rcx,[global]; call 0x21B8B20`
(submit), `mov rcx,[global]; call 0x21B8BD0` (wait), then `0x21B8C80`, back to back. No
consumer count, no array, no registration call between create and submit.

Together those two facts say the registry is meant to be filled later by a call that never
comes — **but that absent call is not what parks the title**, because the dispatcher does not
consult it. Two defects, and the park is the second one: the work is dispatched (115 entries,
count at `vector+0x87C`) and no completion ever arrives to open the gate.

**Run 17 (`20261203T040301Z`, 45 s, log 41 MB) — the entries' own identity, and the call that never fires.** The submit inside the dispatcher is `0x4E53470` (743 bytes), which walks the vector by `[rsi+4]`/`[rsi+8]` with a per-entry kind byte from `[rsi+0x3D8]`; the per-entry work lands in `0x4E53880`, and there the decisive instruction is **`0x4E53906: call qword ptr [rax + 0x50]`** with `rax = [entry+0xE8]`, `rcx = align16([entry+0xE8] + 0xF)`, and `byte [entry+0xF7] = 1` set first. That is the per-entry dispatch — the call that would eventually produce a completion — and it is gated on `+0xE8` being non-zero.

On the machine, for all 115 entries: **`e8 0x0`**. The call never fires. The same three-clause filter precedes it (`al == [entry+0xE2]`, then the `+0xE8` test), so the entries pass the filter and then have nothing to dispatch to.

And the entries are **not objects of ours**: 101 of the 115 have `[entry] = 0` — no vtable at all — and the remaining 14 carry title-side image vtables (`0x56E0DF0`, `0x56E0E00`, `0x56E7CE0`, `0x58D62D0`, `0x58D7340`, `0x58DFDC0`, `0x5A10D50`, `0x5A67E40`, `0x5A75E50` and five more, all inside the image). None is one of the interfaces the loader provides, so the missing completion is not a callback in our HLE layer that failed to arrive — it is a title-side pointer that is null.

**What fills `[entry+0xE8]`, answered by class rather than by offset.** A scan keyed on the
displacement alone is useless here and twice wrong in the trying: the disp8 form of `0xE8`
is `-0x18`, so a naive byte scan returns 584 sites that are all negative offsets, and a
section-tuple slip returned zero from a range that was never read. Keyed properly — a
**qword** store at `+0xE8` (disp32 form) in a function that also writes a **byte** at one of
the entry's own fields (`+0xE0`, `+0xE1`, `+0xE2`, `+0xF7`) — nine functions remain, and the
three largest are in the pipeline module: `0x21C7200` (24 KB, 186 calls), `0x21CD240`
(12.7 KB), `0x21DF740` (23 KB, 170 calls), each with dozens of such stores.

Every one of those stores has the same shape, and it names the object:

```
mov  ecx, 0x68
call 0x144F97130          ; allocate 0x68 bytes
lea  rcx, [rip + ...]     ; three callbacks
lea  r8,  [rip - ...]
lea  rdx, [rip - ...]
mov  [rax + 0x50], rcx
mov  [rax + 0x58], r8
mov  [rax + 0x60], rdx
mov  [rdi + 0xE8], rax    ; the entry now points at it
```

So the entry's `+0xE8` is a **0x68-byte hand-built dispatcher with three function pointers at
`+0x50`, `+0x58` and `+0x60`** — and the call the dispatcher makes, `0x4E53906
call qword ptr [rax+0x50]`, is the first of those three. That fixes the outcome among the
three candidates: **not a constructor and not a platform call feeding the field, but title
code that allocates and installs the callbacks later.** The null means that builder never ran
for these entries.

The other branch is closed too: the class that sets the entry's signature byte `+0xE1 = 1`
(`0x5473DC0`) writes a **byte** at `+0xE8`, a different layout from the dispatcher's qword
read, so the entries are not instances of it. And no constructor among the fourteen
image vtables initialises a qword at `+0xE8` at all.

**OVERTURNED (run 21, `20261203T045734Z`): the records are the other flavour, and the
callbacks are installed on them.** The probe that measures the record's own triple came back
non-zero on every sampled entry — `+0x50`, `+0x58` and `+0x60` all hold image code pointers:

```
entry 0  +0x50 0x14377CCA0  +0x58 0x140004380  +0x60 0x140004380
entry 1  +0x50 0x145912D40  +0x58 0x145955790  +0x60 0x145955790
entry 2  +0x50 0x145AB6B10  +0x58 0x145955790  +0x60 0x145955790
entry 3  +0x50 0x142A10AC0  +0x58 0x140004380  +0x60 0x140004380
stride entry0->entry1 0x110
```

The window around `+0xE8` reads, from `+0xD0`: twelve zero bytes, `be74e1de` at `+0xDC`,
then `+0xE0 = 0`, `+0xE1 = 1`, `+0xE2 = 0`, `+0xE3 = 0xFF`, `+0xE4 = 0x0000` and all eight
bytes of `+0xE8` zero. So these records are XBOX-7's **first flavour**: `+0xE0 = 0`, with the
callback triple already installed **on the record** at `+0x50/+0x58/+0x60`, stride `0x110`,
and `+0xE8` a field this flavour does not use.

That means **the submit's `[entry+0xE8][+0x50]` dispatch is the other flavour's branch**, and
the record was never half-built. Everything this section concluded from the null `+0xE8` —
"constructed but never linked", "a title-side gap we cannot fix" — is withdrawn for that
reason. The completion is installed; the question is which branch runs it, and the unread
candidate is `0x4E53760`, the per-entry worker the submit calls for records whose flavour is
not 2 and whose `+0xE0` is not 3. That function has never been disassembled.

**The dynamic half of that question, answered by traps: none of the nine builders ever
executes.** Build `20261203T045242Z`, run 20 with `GDK_TRAP_BUILDERS=1`. Each builder got a
5–7 byte `jmp` at its entry (displaced bytes chosen per site by decoding, all push-prologue
with no RIP-relative operands) into a cave that bumps a counter, records the caller's return
address, restores every register and flag it touched, runs the displaced prologue, and jumps
back — so the builder would behave identically had it run. `loader: 9 builder traps planted`,
and at the park the reporter printed **`builders with no line above never fired`**: all nine
counters zero, with the park reproduced (`+0x0C 0`, `+0x90 8388723`), the registry still
NULL and 115/115 still passing.

So the static climb is the answer and the title-side reading stands: the builders exist, are
reachable from exactly nine call sites, and **this build never takes any of them**. The
unobservable window is anything *after* the park, which is empty because the title never
returns past it.

**Who installs a dispatcher, and who does not.** The nine builder functions have exactly
**nine direct callers** in the whole image: `0x144F40` (→ `0x1457E0`), `0x19D5DC0`
(→ `0x3F2D330`), `0x1D0C850` (→ `0x3F58A20`), `0x1E00D70` (→ `0x29EB630`), `0x21C7200`
(→ `0x21CD240`, a builder calling a builder and writing `[rdx+0xE0] = 7`), `0x21D0CF0`
(→ `0x21DF740`), `0x2670F60` (→ `0x21C7200`), `0x3AFB710` (→ `0x5CC9000`, twice), and
`0x5C8DE50` (→ `0x1F45850`). **Not one of them fills the entry array.** The only entry-aware
member of that set, `0x144F40`, is a classifier, not an installer: it walks `[+0x40]`, tests
`[entry+0xE0] == 3`, and increments per-category counters at `word [[rbx+0x18] + idx*0x14 +
0xC]` and `+0xE`, with a byte-pair decoder (`0xFD`/`0xFE` tokens) that looks like a
serialised command stream rather than object construction.

So the answer to "does the filler call a builder" is: **there is no filler that calls a
builder.** The dispatch-installation path is reachable from exactly those nine call sites, and
the records our container holds are built by a path that never touches one. They exist at
`+0xE0 = 0` with a null `+0xE8`, and the submit skips an entry whose `+0xE8` is null without
reporting it. That is a title-side gap: half-constructed records, with the construction of
the missing half living on a different path that this build never takes.

**Method note, worth keeping.** Two scans in this section produced confident wrong answers
from a correct tool: a displacement keyed on `0xE8` returned 584 sites that were all
`disp8 = −0x18`, and a section-tuple slip returned zero from a range that was never read.
The rule that works is to constrain by the object's identity rather than by the number —
here, a *qword* store at `+0xE8` (disp32 form) inside a function that also writes a *byte* at
the entry's own field. Offset alone is not identity; width and neighbourhood are.

**Section 18's release is refuted, not merely doubted.** The run printed the key record and its slot: `key record 0x65F54C5380 release+0x78 0x0`. The key record's `+0x78` is **NULL** at the park. Together with the image search (no `call`, no `jmp`, no data qword, no `lea`, no `movabs`, no `mov r32,imm32` references `0x21C3B60` anywhere), the claim that the key record carries a release at `+0x78` is wrong twice over: the instruction does not exist in the image and the slot is empty at run time.

So the stop is now three nulls in a row — registry `+0x10`, entry `+0xE8`, key record `+0x78` — each of them a pointer that the title's own code would have to fill and does not. The next question is what fills an entry's `+0xE8`, and the strongest candidate is a creation call the title makes through the platform and that our loader answers with a refusal.

**One correction the same search forced.** The release recorded in section 18 as `0x21C3B60`
is referenced **nowhere** in the image: no direct `call`/`jmp`, no qword in `.text`, `.rdata`
or `.data`, no `lea`, no `movabs`, no `mov r32, imm32`. The wake `0x1784D0` is an ordinary
function with 83 direct call sites. So that address cannot be the release as recorded —
either it is formed by arithmetic or it was transcribed wrong — and section 18's line should
be treated as unverified until the run prints `[[container+0x618]+0x78]` and its target.

**On the standing goal.** The twelve records are *not* answered by this read, and the
honest statement of where they stand is: four of them are dense code whose ISA family is
identified but whose generation is not, eight are small tables, the archive that would have
named them is retired, and no decoder on this machine can read AMDGPU. They are the step
before a frame, not a frame — and this section rules out the container as the thing that
would have interpreted them.

## 23. The record run: four of the twelve entries are code, and the park's reference scan did not fire (2026-12-03, 02:45)

Build `20261203T023426Z`, one run (`run12.log`, 13 MB, 60 s), device restored and
byte-compared. The twelve entries are now bytes rather than pointers.

### The twelve entries

`distinct` is the number of distinct byte values in the 48-byte head — 16 or fewer is a
table, 28 or more is dense.

| # | offset | length | distinct | head (48 B) | reads as |
|---|---|---|---|---|---|
| 0 | `+0x008` | 388 | 16 | `08d80540 04000000 60001000 42000200 a01605b5 …` | table — the "vertex program" that fails DXIL |
| 1 | `+0x018` | 188 | 10 | `effe3514 00100000 00000000 01000000 1c000000 …` | table — the "pixel program" |
| 2 | `+0x028` | 448 | **28** | `b2e880d5 1381ff03 805d55cf 8c1680d5 …` | **dense code** |
| 3 | `+0x038` | 144 | 10 | `02000000 84000000 66000000 40040200 …` | layout table (small ints) |
| 4 | `+0x048` | 512 | **30** | `04cf80d5 1069ff03 25938ecc a5b180d5 …` | **dense code** |
| 5 | `+0x058` | 176 | 12 | `02000000 a4000000 76000000 40840200 …` | layout table |
| 6 | `+0x168` | 396 | 16 | `08d80540 04000000 60001000 44000200 …` | table, same family as #0 |
| 7 | `+0x178` | 120 | 11 | `f429298c 00100000 00000000 01000000 …` | layout table |
| 8 | `+0x188` | 3904 | **30** | `5e6280d5 c4d7ff03 a5209f5c 863280d5 …` | **dense code, the big one** |
| 9 | `+0x198` | 176 | 12 | `02000000 a4000000 c6030000 40840200 …` | layout table |
| 10 | `+0x1A8` | 512 | **28** | `b4ef80d5 be7bfe03 6d181762 6de280d5 …` | **dense code** |
| 11 | `+0x1B8` | 112 | 13 | `02000000 64000000 76000000 40840100 …` | layout table |

The tables and the code come from two different arenas: the code pointers are all in
`0x654e9xxxx` (entries 2, 4, 8, 10), the tables in `0x65dcexxxx`/`0x65dcd1xxx`. So the
record is not "twelve programs": it is **four pieces of dense code and eight small
tables**, paired.

What the dense entries look like, word for word (entry 4):

```
04cf80d5 1069ff03 25938ecc a5b180d5 9f55fe03 e14592ab
000080d5 0001fe03 c00a0000 0300a0bf 03008fbf 800389be
```

`0x03FF6910`, `0x03FE559F`, `0x00000AC0` and the `d580` group are the shape of VALU
words; `0xBFA00003` is `s_mov_b32 s3, 0`; `0xBF8F0003` and `0xBE890380` sit in the
SALU/branch range. There is no `78 9c` zlib header and no `DXBC`/`DXIL` magic. That is
**instruction-shaped, and not yet decoded** — the honest statement until a GCN/RDNA
disassembler has been pointed at one of them.

This matters beyond the record: section 7 concluded the console shaders exist in this
dump "only as console binaries" inside `shaders.rpf`, with no plaintext code in the
archive. The title is now handing the host **plaintext console code in its own heap**, in
the same record that fails to translate — four entries of it in this state alone.

### The root signature at `+0x00`, and the one caller

`+0x00 = 0x75c6475000`; the four words at it are `0x75b7eb4000, 0, 0, 0` — a pointer to a
pointer and then zeros, no vtable. So it is not obviously a D3D root-signature object; it
reads like a small wrapper that carries one pointer, and section 22's "a description
wearing a costume" stays unproven in both directions.

Exactly **one** distinct caller builds 584-byte descriptions:
`rva 0x24800DB`, args `75e0082000 65dbf24958 1461e06b8 72b383fd28 10 75ddd8c000`.
The fifth argument is `0x10`. One caller and one return address is what the call-response
shim produces, so the *builder* of the record is still unfound — but the caller set is
closed at one, which rules out "several producers with different shapes".

### What did not fire, and then did

### The ISA, by hand

Nothing on this machine disassembles AMDGPU: the NDK's clang has no `amdgcn` target, its
`llvm-mc` registers no AMDGPU backend, and capstone 5.0.7 has no AMDGPU architecture at
all. So the four heads were decoded by their encoding prefixes:

- bits[31:23] in `0x17D`..`0x17F` mark **32-bit SOP1**: `0xBE890380`, `0xBFA00003`,
  `0xBF8F0003`, `0xBEFE0A7E`, carrying opcodes `0x00`, `0x03`, `0x04`, `0x0A` — the
  mov/branch-class SALU ops (`0x03` is `S_MOV_B32` in that table).
- words beginning `0xD5` (`0xD580E8B2`, `0xD5800000`, `0xD580CF04`, …) are the first dword
  of a **64-bit VOP3 pair** (`0xD5` = bits[31:26] `0x35`); the next dword (`0x03FF8113`,
  `0x03FE0100`) is its second half.
- **The one shared run sits at `+0x18`, not at `+0x00`.** Bytes `0x00–0x17` differ in every
  blob (`b2e880d5 1381ff03 805d55cf 8c1680d5 56d5ff03 3e1a1f52` for #2 against
  `04cf80d5 1069ff03 25938ecc a5b180d5 9f55fe03 e14592ab` for #4); bytes `0x18–0x27` are
  identical in all four — `000080d5 0001fe03 c00a0000 0300a0bf`, i.e. `0xD5800000`,
  `0x03FE0100`, `0x00000AC0`, `0xBFA00003` little-endian; bytes `0x28+` differ again. An
  earlier version of this bullet placed that run at the head of every blob, which made four
  different shaders appear to open with the same 16 bytes. They do not.
- **The code starts at `+0x24`.** XBOX-3 drained this on the full bytes and on real shaders
  from our own dumps, and both answers replace what this section first guessed: the shared
  word at `+0x24` is `0300a0bf` = `s_inst_prefetch 0x3`, the actual first instruction, so
  `+0x18` (this section's earlier "header" guess) prepends two words that only happen to
  decode as a VOP3 and a VOP2. Walking from `+0x24` consumes **every word, zero unresolved,
  landing exactly on `s_endpgm`** in all four: 35 / 57 / 749 / 44 instructions, code
  180 / 276 / 3676 / 264 bytes.
- no VLIW packet form, and no dual-issue `VOPD` pair, in these 192 bytes.

**The generation is named: AMD RDNA 2 / GFX10.3, console target `gfx1013`** (Scarlett; PS5's
Oberon reports the same one). Two markers settle it, both gfx10.3-only SOPP opcodes:
`s_inst_prefetch` = `0x20` (`0300a0bf` at `+0x24`) and `s_code_end` = `0x1F`
(`00 00 9f bf`). So the long runs of `0xBF9F0000` that this section first called "filler" are
the compiler's own **end-of-code marker**, and the record's declared lengths are *allocation*
sizes, not code lengths. Entry #2 is a pixel shader (four `v_interp_p1_f32`, four
`v_interp_p2_f32`); entry #8 is the large one with ten `image_*` operations. Note that gfx10's
VINTERP tag is `110010`, which RDNA3 later gave to VOPD — a decoder built for the wrong
generation decodes these four blobs into plausible nonsense, which is exactly what happened
here before the opcode tables were consulted. The full write-up, the recipe and the numbers
are in §25 and in `handoffs/xbox-shaders/isa-findings.md`; the work is XBOX-3's.

Section 7 said the title's shaders "exist on this dump only as console binaries" inside
`shaders.rpf`, so drawing "needs either a translation of the console shader format, or a
replacement of the title's shaders". **That sentence was wrong, and it has been steering
work away from the runtime for a week:** the title hands this host plaintext console code
in its own heap — four entries of it in one 584-byte record — so the translation track has
a source that does not need the archive opened at all. XBOX-4 byte-matched these prefixes against the full
411,695,600 bytes of `shaders.rpf`: **all four are absent, at 32-byte and at 8-byte
granularity.**

**Withdrawn: the archive is not retired, and the paragraph that retired it was wrong.**
XBOX-3 found that the four dense blobs are Xbox shader programs inside an **`XBCH`
container** that inflates — zlib at `+24` — into an **`FSSM`** image, and that a project
already carves **26,503 RDNA2 shaders out of `shaders.rpf` without its encrypted TOC**. So
the archive very likely holds this same code **compressed**, which is precisely why a raw
32-byte search across its 411,695,600 bytes found nothing: a byte search cannot see through
compression. The negative was a property of the method, not of the content. What survives of
the original paragraph is its arithmetic — 5,575 is a *name* count, not a program count —
and the lesson, which is the same species as the 48-byte window and the `disp8 = −0x18`
scan: **the search was sound and the layer was wrong.** That is three negatives this week
produced by how we looked rather than by what was there.

The corpus is still worth collecting, because the runtime needs no unpacking: one run can
keep every distinct **code** entry the title passes — hash each blob, one copy per distinct
hash, 64 KiB per blob, hard caps of 32 MB and 4,000 blobs, a summary line saying how many
distinct blobs, how many bytes, and whether a cap was hit. That answers the true size of the
program set and gives the ISA decode material instead of four samples.

### The park, measured

Run 12's park row was written (`container-dump.txt`, 191 bytes) and the block after it —
container dump, `+0x0c`/`+0x90`, the reference scan — was skipped, gated on the container
being readable. The row itself repeats section 21's identity: object `0x65dfa36370`,
`[obj] 0x10000000000`, `fn+0x50 0x1421b8f00`, `state+0x68 0x6500000001`, `event+0x70
0x321`, `delegate+0x80 0x65dfa35dd0` with vtable `0x146186300`.

The gate was rebuilt to the rule this run establishes: **gate on the row's presence, never
on the contents of a field**, guard every read, and write every outcome. It fired first try:

```
park answers slot 0x65e4096370 container 0x65e4095dd0 +0xc 0 +0x90 8388723
references to the container 0x65e4095dd0: 35 in 268447744 bytes scanned
references to the park's slot  0x65e4096370: 1 in 268447744 bytes scanned
```

- `+0xc` is 0 and `+0x90` is `0x800073`: the same 115 section 20 read, with the `0x800000`
  in-flight bit set. The list is empty because the count is flagged in flight, not because
  nothing ever queues.
- **The container is referenced 35 times** in the process — at `0x150000130` and across
  `0x646c1f2xxx` and `0x646c34exxx`. It is shared, so "nothing can ever queue work into it"
  is refuted.
- **The slot inside it is referenced once**, at `0x150000100` — the loader's own probe page.
  Nothing else in the process knows `+0x5a0` exists.

So the question is no longer whether anything can reach the container. It is why the 35
holders never touch `+0xc`, while the slot at `+0x5a0` has no holder but the probe.

## 22. The 48-byte block does not name the archive, and the two blobs are tables (2026-12-03, 02:40)

The ladder in the order it was ordered. No device run.

### 1. The 48 bytes at `+0x130` are not an RPF key list

The block is six 64-bit values, byte-identical across runs and across
`testdata/unnamed-description.bin`:
`e9f7d6b25f749535 98ef918e189e6624 72aca66ad56d73c7 442370c4d0331eb1 8e52526ea9c71425 be1a2604875ac7af`
— twelve 32-bit halves, not printable. Against `shaders.rpf` (411,695,600 bytes):

| test | result |
|---|---|
| the 48 bytes as a byte string anywhere in the archive | **absent** |
| any of the 12 dwords against the 2,123 distinct `*_<8hex>_Wrapped` name hashes (26,503 name occurrences; families `VS_`, `VTexTG_`, `MSNC_`, `PS_`, `CS_`, `ptfx`, …) | **0 matches**, either byte order |
| any of the 6 qwords in `data.rpf` (481 MB), `common.rpf`, `appdata0.rpf` | **absent** |
| any of the 6 qwords in the title's executable (120 MB) | **absent** |
| md5 / sha1 / sha256 / blake2b / crc32 / fnv1a-64 / xxh64 of the 388- and 188-byte blobs, and of the description's `0:0x130` and `0x08:0x68` | **no match** to any qword |
| the first qword in `shaders.rpf` | one hit, `0x10326358` |

The one hit looked like the smoking gun and is not. `0xe9f7d6b25f749535` sits at the
end of a dense program body, immediately before the pattern `u64 1, u32 0,
0x50002000`. That pattern occurs **three times in the whole archive**, and the third
occurrence is preceded by zeros inside a shader-set definition whose name survives in
the file as `form_shaders_swatch` (`0x1057436A`). So the eight bytes in front of the
block are the tail of whatever precedes it — a body's last word or a zero-filled table
row — not a dedicated id field. The match is adjacency, not identity.

**Verdict:** the title is not naming `shaders.rpf` entries with this block, by name
hash or by stored id. The "asking its cache for console programs by identifier" theory
is eliminated by this comparison, not just unsupported.

### 2. The two blobs in hand are tables, not code

Only two of the twelve `{pointer, length}` pairs were ever captured: the 388-byte
vertex and the 188-byte pixel, kept as `testdata/unnamed-vertex.bin` and
`unnamed-pixel.bin`. Measured against the real DXBC fixtures and against random bytes
of the same length:

| bytes | entropy (bits/byte) | distinct byte values | all-zero dwords | `s_endpgm` | 16-byte windows decoding as ≥4 x86-64 insns |
|---|---|---|---|---|---|
| `unnamed-vertex` 388 | **2.562** | **39** | 34 | 0 | 0.81 |
| `unnamed-pixel` 188 | **1.894** | **27** | 21 | 0 | 0.93 |
| `container-vertex` (DXBC) 992 | 5.424 | — | — | — | 0.71 |
| `container-pixel` (DXBC) 964 | 5.350 | — | — | — | 0.62 |
| uniform random 388 | 7.442 | — | — | — | 0.47 |

The first sixteen bytes decode as `or al,bl; add eax,0x440; add byte ptr [rax],ah;
adc byte ptr [rax],al; add byte ptr [rdx],al` — no prologue, ending in writes through
`rax` and `rdx`, which is what decoding a table looks like. Entropy under two bits per
byte with 27–39 distinct values in 188–388 bytes is a **table of small integers and
zeros**: not machine code, not compression, not ciphertext. "Program table" therefore
needs the same care as "description": these entries are small structured records.

The other four pairs (448, 144, 512, 176) and the second array (396, 120, 3904, 176,
512, 112) have never been captured as bytes — only as pointer and length. Any claim
about them is a guess until a run dumps all twelve.

### 3. The two "capture" rvas are return addresses, not producers
`0x24800DB` and `0x2479A8D` are the instructions *after* the title's HLE calls
(`call qword ptr [rax+0x218]` at `0x24800D5`, `[rax+0x2B0]` at `0x2479A87`). They are
the return addresses the loader records; they neither read nor build the 584-byte
object, so matching a root-signature pointer at them cannot find the producer. The
producer has to come from the call itself, and the log already prints it:
`hle: first d3d12.Device slot 57 (+0x1c8) from 0x14247757e, args 0x75e00b7000
0x65dcbec110 0x1461e06b8 0x72d11ffdc8 0x65dc381890 0x9ebc13`. Section 21's closing
sentence was wrong on this point.

### 4. Which layout explains the record, scored

The Captain asked for the record's offsets printed against both candidate layouts for the
same bytes. Scored mechanically over the failing record's **60 non-zero dwords out of
146**:

| layout | non-zero fields it accounts for | where it leaks |
|---|---|---|
| **B: `{root signature}`, six pairs, id block, six pairs** | **58 of 60** | none: every non-zero dword falls inside a pair, the `+0x110` block, a pointer or the `+0x130` id, and **nothing non-zero sits in its two gaps** (`+0x68`..`+0x10F`, `+0x1C8`..`+0x247`) |
| A: canonical `D3D12_GRAPHICS_PIPELINE_STATE_DESC` | 15 fields are non-zero, but only 5 are sensible (`root sig`, `VS`, `PS`) | reads pairs 3–6 as `DS`/`HS`/`GS`/`SO` (giving `SO NumEntries = 176`, invalid), the id block and pointers as blend/raster/depth (`cull 1276895744`, `compare 3663525420`), and the final zero gap as `topology 0`, `targets 0` |

The only dwords layout B does not cover are `+0x00`/`+0x04`, the root-signature pointer —
a 16-byte header in front of the first array, not a member of either layout. So the record
reads as **two fixed-capacity arrays of six `{pointer, length}` entries plus a 16-byte
header and a 48-byte id block**, and layout A is a costume over the first four entries.

That is the evidence for the overnight question: the record is **interpretable state with
a clean schema**, not yet a dead end — and the run in section 5 settles the rest.

### 5. The overnight goal, stated so tomorrow's reader is not over-promised

**By morning: know whether the twelve records are interpretable state or a dead end. Not
a frame.** The run that decides it dumps, from one session: all twelve entries' bytes (not
just the two that were saved as fixtures), the root-signature object at `+0x00` and what it
is, the caller and six arguments of the pipeline-creation call, and at the park whether
anything in the process references the container at all. The last one matters because the
flags word that gates the extra workers is a literal zero by construction: the title builds
one worker on any hardware, so the producer of the container's work is not in that cluster,
and "who points at this container" is the question that replaces "who produces".

## 21. The two reads: `0x21b8f00` is a per-park initialiser, and the failing description is a blob table (2026-12-03, 02:20)

No device run. The two reads section 20 left, taken in the order it left them.

### `0x21b8f00` is a one-shot CRT initialiser, and it ignores its argument

`0x21B8F00` is `e9 ab d6 7d 03` — a five-byte `jmp 0x59965B0`. What runs is a CRT
initialisation sequence, not a completion and not a release:

| rva | instruction | what it does |
|---|---|---|
| `0x59965B0` | `mov ecx,2` | argument for the next call |
| `0x59965B5` | `call 0x1C99690` | `call 0x4EC8B60`, then `jmp 0x583FEC0(ecx=2)`; both index `gs:[0x58]` and read `[ptd+8]` |
| `0x59965BC` | `call 0x5996610` | `mov rax,[0xAAD3CE0]; mov rcx,[rax+8]; mov rax,[rcx]; jmp [rax+0xD0]` |
| `0x59965C1` | `call 0x1C99740` | builds a 21-byte key on the stack (`movabs rcx,0x3162A55DA09E908E` and a byte loop), `call 0x1ADCC20(key, 0)`, stores the result in a global |
| `0x59965C6` | `call 0x1C996B0` | one-time byte at rva `0x7453ED4`: if unset, set it |
| `0x59965CB` | `call 0x1C996D0` | a guarded one-time init (byte `0x7453EBD`, qword `0x7453E70`, sets byte `0x9E58138`) |
| `0x59965D0` | `call 0x1C99520` | `mov ecx,1; mov dword [0x6842894], 1` |
| `0x59965D5` | `lea rcx,[0x71275C0]` | the exit table |
| `0x59965DC` | `jmp 0x59965F0` | `call 0x1C99500` (per-thread query: `gs:[0x58]` → slot → `byte [ptd+8]`, `test [ptd+0x12D8]`), then `jmp 0x1C99540` |

`0x1C99540` is the CRT's onexit registration: it takes a lock (`call 0x4B40`),
`lock cmpxchg [table+0x20], guard` once, links `[table+0x18]` into a list whose head is
a global, and bumps the count. The table is the qword at rva `0x71275C0` — static
`.data` holding data, not a pointer into the image, so it is a CRT table and not a
container field. `0xAAD3CE0`, the global the dispatch reads, is in `.data`'s
zero-filled tail and is therefore null until a runtime initialiser fills it: the
`+0xD0` call goes into an object the image does not describe.

**It never reads its argument.** The only writes to `rcx` in `0x59965B0` are
`mov ecx,2` and `lea rcx,[0x71275C0]`; no instruction dereferences the pointer it is
called with. Whatever the slot is, this routine does nothing with it.

### Who runs it: the futex wait, once per park

```
0x21B8BD0 park(context):
  0x21B8BD8  add  rcx, 0x5a0              ; rcx = context + 0x5A0 = the slot
  0x21B8BDF  call 0x258DB70
0x258DB70(slot):
  rsi = [slot+0x78]      ; 0x258DB7A - the key record
  rdi = [slot+0x80]      ; 0x258DB7E - the context
  eax = [slot+0x68]      ; 0x258DB85 - the state word
  if (eax) { lock xadd dword [slot+0x68], 0x80000000   ; 0x258DB94
             if (old == 0) 0x1784D0([slot+0x70])       ; 0x258DB9D - wake the event
             [slot+0x68] = 0 }                         ; 0x258DBA6
  [[gs:[0x58]][0] + 0xFE8] = rsi                       ; 0x258DC05
  [[rdi] + 0x20](rdi, rsi, 1)                          ; 0x258DC0F
  rcx = (slot + 0xF) & ~0xF                            ; 0x258DC12
  call [slot+0x50]                                     ; 0x258DC1A  <- 0x21B8F00
  [[rdi] + 0x28](rdi, rsi)                             ; 0x258DC26
  [[gs:[0x58]][0] + 0xFE8] = 0
  0x6AED0(rdi, rsi, 0, 7, 4)                           ; 0x258DC4B
```

The probe's row is this slot, and the arithmetic proves it rather than suggesting it:
the loader hooks `0x258DB70`'s entry, so `rcx` there is the slot, and
`0x65dfe076b0 - 0x5A0 == 0x65dfe07110` — exactly the container the factory publishes
at `[0x9844898]`. The `+0x80` the store routine wrote (`0x12EC210()`, i.e.
`gs:[0x58] -> [0] -> [+0x128]`) is that same `0x65dfe07110`. Section 18 said the probe
object and the park's container were "a different instance"; they are one instance and
its `+0x5A0`.

Two corrections follow, and both matter for the next instrument.

- **`+0x50` is `0x21B8F00`, not `0x21C3B60`.** The registrar `0x1D674F0` wraps the
  caller's record in a second closure whose invoke is `0x21C3B60` and hands that to
  `0x1C86590`, which publishes it as the key record it stores at `+0x78`; the
  **caller's** descriptor `{&stack_byte, 0x21B8F00, 0x4380, 0x4380}` is the one
  `0x5C8E2C0` copies to `+0x50`/`+0x58`/`+0x60` (`0x5C8E2F6`, `0x5C8E2FE`, `0x5C8E306`).
  `0x21C3B60` — the release: `lock xadd dword [obj+0x68], -1`, notifying
  `0x5930([obj+0x70])` on the `0x80000001` transition — lives in the record at
  `+0x78`, not in the slot.
- **The wake call takes `+0x70`, not `+0x50`.** `0x258DB9D` loads `[rbx+0x70]` (the
  event, `0x321` this run) and calls `0x1784D0` with it. `+0x50` is a function
  pointer; `+0x70` is the event handle.

So one park does: set `+0x68` in flight, wake `+0x70` if a waiter was pending, clear
the count, `[vtable+0x20]`, the slot's `+0x50`, `[vtable+0x28]`. The callback the wait
invokes is a one-shot CRT initialiser that ignores its argument, so it cannot be what
completes the operation — the completion the parked thread wants is the release at the
key record, reached through the context vtable, and the stall is that neither count
(`+0x48` driver, `+0x608` submit) is ever decremented by anything.

A whole-`.text` sweep (100 MB, 72.9 s) finds **4,025** `call qword ptr [reg+0x50]`
sites image-wide, so a count of call sites says nothing here; the identity above is
what names the consumer.

### The two descriptions, side by side from `+0x58` down

Both are 584 bytes. The working one is `testdata/container-description.bin`; the
failing one is `testdata/unnamed-description.bin`, and the run-11 bytes rebuilt from
the log's `the state that names no program` lines match it at every length field and
in a **byte-identical 48-byte block at `0x130`** — only heap addresses differ. So this
is the object's type, not a transient.

| offset | working (the host's own fields) | failing (what is there) |
|---|---|---|
| `+0x00` | 0 | `0x75d248a000`, a root-signature pointer |
| `+0x08`/`+0x10` | `0x14688e13c`, `0x3e0` — DXBC vertex (`44584243`) | `0x65da786808`, `0x184` — 388 bytes, head `08d80540…`, not DXBC |
| `+0x18`/`+0x20` | `0x14688fc6f`, `0x3c4` — DXBC pixel | `0x65da78698c`, `0xbc` — 188 bytes, head `effe3514…` |
| `+0x28`..`+0x60` | 0 (no DS, HS, GS, stream output) | four more `{pointer, length}` pairs: `448`, `144`, `512`, `176` |
| `+0x68`..`+0x10F` | blend desc starts at `+0x80`; first non-zero `+0x90` (RT1: `enable 1`, `src 1`, `dst 4`, `op 15`) | **zero — 0xA8 bytes of it** |
| `+0x110`/`+0x118` | blend | `0x00000150…` packed, `0x0401000000000160` |
| `+0x120`/`+0x128` | blend | two heap pointers |
| `+0x130`..`+0x15F` | blend | a 48-byte id block, identical every run |
| `+0x160`/`+0x168`/`+0x170` | blend / raster run-up | a heap pointer, then `{pointer, 396}` |
| `+0x184`/`+0x188` | raster `fill 3`, `cull 1` | `{pointer, 120}` — the host reads a pointer's low dword as `cull` (`1276895744`) |
| `+0x1B0`/`+0x1B4`/`+0x1B8` | depth `enable 1`, `write 2`, `compare 1` | `{pointer, 3904}`, `{pointer, 176}` — `compare` reads `3663525420` |
| `+0x1E4`/`+0x1EC` | input array 0, count 0 | 0, 0 |
| `+0x1F8`/`+0x1FC`/`+0x200` | topology 3, targets 1, RTV0 `0x1c` | **0, 0, 0 — with the last 0x80 bytes zero to the end** |
| `+0x168`..`+0x1C7` | — | six more `{pointer, length}` pairs: `396, 120, 3904, 176, 512, 112` |

The zeros answer section 20's question. They are not "the title asking for a state with
no render targets": they are the **two gaps in a twelve-entry blob table** —
`+0x68`..`+0x10F` between the two six-pair arrays and `+0x1C8`..`+0x247` after the
second. The host reads those gaps as blend (`+0x80`..`+0x183`), raster (`+0x184`),
depth (`+0x1B0`) and topology/targets/formats (`+0x1F8`..`+0x20F`), so it sees "no
blend, no depth, topology 0, no targets", and every field it does read that is not a
gap is a pointer fragment (`cull`, `compare`).

That is a **program table**: twelve `{pointer, length}` pairs, a root-signature
pointer, three heap pointers and a 48-byte content id. The kind byte was right about the
length and wrong about the content, which is what the loader's disagreement line says
and why the refusal is correct rather than a host offset bug. What is still unanswered
is *why* the loader hands that object where a description is expected; the marker to
match in the next read is the table's `+0x00` root signature (`0x75d248a000`) at the
site that fills the host's description slot.

## 20. The container's field map, read from the object, and what the failing description is (2026-12-03, 02:05)

Build `20261203T015155Z`. The guessing stops here: at the park the loader writes the
whole container to a file beside the title, because logcat drops runs of lines exactly
when the fault reporter is busiest (section 19). One run, one dump, pulled with
`run-as`.

### The dump

```
loader: park row 0: object 0x65dfe076b0 [obj] 0x0 fn+0x50 0x1421b8f00
  state+0x68 0x6500000001 event+0x70 0x321 p+0x78 0x65e0f351e0
  delegate+0x80 0x65dfe07110 [delegate] 0x146186300
loader: container dump 0x65dfe07110
  0x000: 0000000146186300 0000000000000000 0000000000000000 0000000000000000 0000000000000000 000000f90000013c
  0x030: 00000065e0f63860 000000f90000013c 00000065e0f61540 0000006500000001 0000000000000320 000f000000000005
  ...
```

The full 4,145-byte file is `~/.capy/work/xbox8/container-dump.txt`. At the offsets
the code uses:

| offset | value | what it is |
|---|---|---|
| `+0x000` | `0x146186300` | the container vtable (rva `0x6186300`) |
| `+0x01c` | 0 | the driver's drain-queue test: false |
| `+0x048` | 1 (dword) | **in-flight count: one operation, none completed** |
| `+0x050` | `0x320` | not the closure's invoke; a small per-run value |
| `+0x090` | `0x73` (115) | a small state value, not zero |
| `+0x098` | `0x65dfe07110 + 0x48` | the container points at its own in-flight word |
| `+0x0b0` | `0x7e` (126) | the driver's early-return test: non-zero, so it goes on |
| `+0x5a0` | 0 | no gate *object* at this offset |
| `+0x5e8`..`+0x600` | `0`, `0x1421b8f00`, `0x140004380`, `0x140004380` | a closure-shaped trio: captured, invoke, and `0x4380` twice |
| `+0x608` | 1 (dword) | **the gate count section 15 has the submit incrementing** |
| `+0x628` | `0x46_00000080` | map capacity `0x80`, 70 entries |
| `+0x630` | `0x65e0f3e4b0` | the map's entry array |

Two counts, both 1, is the stall written into the object: the submit counted one
operation at `+0x608` (exactly section 15's `lock inc dword ptr [rsi + 0x608]`), the
driver counted one in flight at `+0x48`, and nothing in the image completes either.
Section 18's `+0x50`/`+0x90`/`+0x5a0` are not those fields on this object, and there
is no gate pointer: the count is inline.

Everything from `+0x120` to `+0x45f` and most of `+0x468`..`+0x570` is zero, so the
object is a header, a closure block at `+0x5e8`, the gate count and the component map —
that is the whole object, not a fragment of a bigger one.

`0x21b8f00` is also the wait object's `+0x50` (`fn+0x50`), so the container's closure
invoke and the wait object's callback are the same function. What that function is,
is the next static read.

Only one park reached the futex site this run, so there is no second dump and no
changed-word marks. The loader marks them with `*` when there are two.

### The 205,920 presents is the title's own `PresentX`

Run 8's `presents=205920` comes from `d3d12.CommandQueue` slot 32 (`PresentX`): the
loader's own counter in that handler printed `hle: present 205920 sees count 1 …`, and
the host's present count equals it exactly. The host never calls its own present
callback — its swap-chain heartbeat is a separate counter at 60/s. So the number is the
title's presents, not the host's re-presents.

It is reproducible in one direction: the three runs without `GDK_CAPTURE_PIPELINE`
presented four times (runs 9, 10, 11), the one with it 205,920 (run 8). The park is
unchanged in all of them (same rva `0x585f3f0`, `rdx` null, twice a run), so the
*main* thread is parked every time; what varies is whether the title's present loop
spins. Run 8's futex row had `[obj] 0x10000000000` and a guest fault at
`0x10000000068` right after it; run 11's had `[obj] 0x0`. Four was never a property of
the title, and the present count is timing-bound.

### What the failing description is made of

The host now dumps the whole 584-byte description of a state whose kind and sniff
disagree, twice per run. Reconstructed from the run:

- `+0x00` = `0x75d248a000` (root signature), `+0x08` = `{0x65dd216928, 388}`,
  `+0x18` = `{0x65dd216aac, 188}`, and three more pairs at `+0x28` 448, `+0x38` 144,
  `+0x48` 512 — the canonical description's head.
- `+0x60` through `+0x1f0` are **zero**: no blend, rasterizer or depth state, no input
  layout, no primitive topology, no render-target formats, no sample count.
- The programs' first 64 bytes: vertex `08d8054004000000 60001000 42000200 …`, pixel
  `effe351400100000 00000000 01000000 1c000000 …` — neither DXBC nor DXIL.

The working state's description, by contrast (the 688-byte stream's conversion, which
is `crates/victory-gpu/testdata/container-description.bin`): topology 3, one render
target, RTV format `0x1c`.

So the failing state is not a complete graphics pipeline state: its head names a root
signature and five shader-shaped pairs, and its tail is empty. Either the title's
struct is not the canonical description below `+0x58`, or it creates this state for
something that is not this draw. That is the next question, and it is now a question
about bytes in hand.

## 19. The kind byte lands, and the stream it was written for does not exist (2026-12-03, 01:45)

Build `20261203T012744Z`, two device runs through the launcher: 50 s with the
pipeline capture, then 40 s without it.

### The change

The loader now says which call a pipeline blob came from, and the host decides from
that instead of the length. `Probe/bridge.cpp` appends
`pipeline_kind(handle, bytes, size, kind)` to `VictoryLoaderHost` and falls back to
`pipeline` when the host does not supply it (1 = description, 2 = stream, 0 = not
said); `Probe/loader.cpp` passes 2/1 at `pipeline_from_source` and 1 at slot 57;
`bridge.rs` stores the kind beside the bytes; `frame.rs`'s `build()` takes it,
falls back to the length when it is unknown, and warns when the flag and `sniff()`
disagree, naming which won. Six fixture tests cover the decision — including a real
688-byte stream as a fixture — and the build gate ran them green before it stamped.

### The run says there is no 584-byte stream

The loader's own capture lines, counted by function, run 8:

| capture | caller | captures | what arrives |
|---|---|---|---|
| slot 57 `CreatePipelineState` | `0x247757E` | 24,225 | `a description, 584 bytes`, head a root-signature pointer |
| `pipeline_from_source` | `0x24800DB` | 2,689 | **`a description, 584 bytes`** |
| `pipeline_from_source` | `0x2479A8D` | 14 | `a size-and-pointer stream, 688 bytes` |

Run 7's table called the middle row `{size = 584, pointer}` **streams**. It is not.
The line reads `source 0x65ddf746b8 a description, 584 bytes from 0x65ddf746b8`,
where the two numbers are the size and the address the copy came from — the same
pair the code prints for a description — and the head is a canonical description
(`75e10b8000 65ded0a0f0 1c …`). The `streamed` test never fired there. There is no
584-byte stream in these runs: the ambiguity the kind byte fixes is real in the code,
and nothing the title does reached it.

### What the two states that are built did

Only two states are ever bound by a drawn list, in both runs, unchanged:

- `0x75b7cc5000`, 688 bytes, `streamed=true` → walked, `subobjects=15`, ready.
- `0x75d0fe8000`, 584 bytes, and the new line names it:

  `the loader's kind and the bytes disagree: the kind wins, the sniff is only a
  check key=0x75d0fe8000 bytes=584 kind=Description sniff=Unnamed walked=false`

So the failing state arrived as a **description**, and the kind byte read it
canonically exactly as the length rule did. The run-8 capture ties it to the call:
one description-site capture carries exactly the state's stored head
(`75d27fc000 65def26338 184 65def264bc bc …`), at `0x247757E`; the other lines that
name those two pointers are this host's own header print, not captures. Its two
programs are still 388 and 188 bytes with no container magic, and `build()` still
refuses with `the container did not parse (code -4)` — 8 refusals in run 8 and 4 in
run 9, one per drawn list that binds it, the same count run 7 produced.

The 2,689 584-byte descriptions from `0x24800DB` are created and never drawn, so the
kind byte changed no branch on this run — and on this evidence could not have.

### The park identity: the probe had the right instance all along

`the factory's container [0x9844898] 0x65dfac9600 vtable 0x146186300 (rva 0x6186300),
… the park's object 0x65dfac9600 is the same instance, the probe's object 0x65dfac9ba0
is a different instance`

`[0x9844898]` — the `this` the submit and the park load into rcx (`0x21B8A5D`,
`0x21B8A69`) — is the object the futex row reaches through `[obj+0x80]`. The probe's
own object is a vtable-less wait object, and its `[0] == 0` says nothing about the
container. So section 18 was reading the driver's instance after all, and the offsets
are what is wrong: on the container, `+0x50` is a small value that changes per run
(`0x2a4`, `0x16d`, `0x320` — not the closure's invoke `0x21C3B60`), `+0x90` is 115
(not zero), and `+0x5a0` is null (no gate to read `+0x68` from). Section 15's gate
count is incremented directly at `container+0x608`. The closure trio and the gate
section 18 places at those offsets belong to another object or to offsets not yet
found.

### What the run contradicted, besides the plan

- **"The title presents four times."** Run 8 presented **205,920** times
  (`presents=205920`, ~5.5k/s) with the capture on; run 9, 40 s without it, presented
  four. The count is timing-bound, as section 12 warned for the loop; four is not a
  constant.
- **`logcat -d` loses lines this loader needs.** Run 8's ring-buffer dump lost every
  park line — none of the four printed — while a streaming `logcat` in run 9 kept
  them, with nothing in the code changed between the runs. Park evidence on this
  device has to be captured streaming, not from `-d`.

## 18. `+0x58` is two different things, and neither of them is the missing work pointer (2026-12-03, 00:05)

Static only. This section corrects section 16 where it conflates the **vtable slot** at `+0x58`
with the **instance field** at `+0x58`. They are separate; the park is caused by neither.

**Correction (01:45):** the instance this section reads *is* the driver's — the park's
object and `[0x9844898]` are the same address (section 19) — but its `+0x50` is not the
closure's invoke, `+0x90` is 115 and `+0x5a0` is null on that object. The closure and
gate placement below is therefore wrong about this object, not about a different
instance.

### The family is 24 vtables, 9 with a real `+0x58`, and none of them is a thunk

Scanned `.rdata` for `+0x38 = 0x140509B9B0` (the in-file pointer is the VA, not the rva —
`0x509B9B0` alone returns zero hits):

- **24 vtables**, of which **15** keep `+0x58 = 0x503F490` and **9** have a real one.
- Section 16's list of seven was missing two: **`0x655CEC0`** and **`0x6567010`**, both genuine
  twelve-slot vtables (12/12 slots in `.text`, same `+0x38`/`+0x40`/`+0x48`/`+0x50` as the rest).
- Each real `+0x58` is a **predicate returning a byte**, 13-60 bytes: `0x21C6DB0`
  (`rax = [rip+0x77E3F89]; al = [rax+0x6F9]; ret`), `0x60EC20 -> 0x60EC30` (lazy flag through
  `0x4F7B6A0`), `0x1DD990` (two globals combined), `0x3910440` (`al = [rip+...]; xor al,1; ret`),
  `0x7A95F0`, `0x2097650`. **None of them stores to `[reg+0x58]`** — scanned each function for
  every write form.

So the slot is read-only from outside and answers a bool. "Module init thunk" was wrong.

### What the driver does with it, in full

```
0x509b44f  lea  rcx, [rip - 0x5bfc6]      ; = 0x503F490, the base no-op
0x509b456  mov  rdx, [rax + 0x58]         ; rax = [this], so this is the VTABLE slot
0x509b45a  mov  eax, 0                    ; the default answer
0x509b45f  cmp  rdx, rcx
0x509b462  je   0x509b469                 ; base -> skip, al stays 0
0x509b467  call rdx
0x509b469  mov  byte ptr [rsi + 0x70], al ; the answer is cached at instance +0x70
```

and then the part section 16 stopped before:

```
0x509b47a  movsxd rax, dword ptr [rsi + 0xc]
0x509b47e  test   rax, rax
0x509b481  jg     0x509b672               ; walk the work list only when +0xc > 0
0x509b487  cmp    word ptr [rsi + 0x90], 0
0x509b48f  je     0x509b640               ; no second list either
...
0x509b640  (two stack flags are zero) -> 0x509b65e: epilogue, ret
```

On the container both `[this+0xc]` and `[this+0x90]` are zero after `prepare`, so the driver
returns with `[this+0x48]` left at 1. **The park is the container having no queued work, not
the `+0x58` skip** — the predicate's value only lands at `+0x70` and is never read on this path.

### The instance trio at `+0x50`/`+0x58`/`+0x60` is installed, and it is a closure, not work

The registration pass section 16 found does install those fields:

- `0x5BF0B10` (46 bytes): allocate `0x638` (`0x4F97130`), `call 0x1DECCB0`, publish to
  `0x9844898`, `jmp 0x1DECC30` (once-guard + `0x5B41260`).
- `0x1DECC30` -> `0x5B41260` -> `0x5B47FF0` at `0x5B4154E` -> `0x1D674F0` builds a four-slot
  closure `{captured, 0x21C3B60, 0x1167B0, 0x4380}` and hands it to `0x5C8E2C0`, which stores:
  `[+0x50] = 0x21C3B60` (`0x5C8E2F6`), `[+0x58] = 0x1167B0` (`0x5C8E2FE`), `[+0x60] = 0x4380`
  (`0x5C8E306`), then inserts the closure into the map at `+0x628`/`+0x630` (`0x1B8E670`).
- Those three are the `std::function` shape, not a work item: `0x21C3B60` is the invoke,
  **`0x1167B0` is a four-instruction copy helper** (`if (rcx) *rcx = *rdx; ret`), `0x4380` is
  `ret`. Nothing in the trio queues anything.

`0x21C3B60` is referenced **exactly once in the image** — the closure builder at `0x1D67504`
(`lea r9,[rip+0x45C655]`, verified by disassembly). Any call of it is therefore indirect
through `[obj+0x50]`; the only such call on this thread's path is the driver's in-flight
branch at `0x509B6E4`, which needs a second submit to be reached.

### No derived constructor exists to be chosen

`0x1DECCB0` stores one vtable, unconditionally: `0x1DECCE6 lea rax,[rip+0x4399613]` ->
**`0x6186300`**, `0x1DECCFC mov [rsi],rax`. There is no test on the way (the only branches are
an allocation NULL check and a `[rsi+0x592]` word that decides whether to zero some arrays).
The barrier reaches exactly this constructor; nothing decides a class.

### What that leaves

The open question is no longer "who installs a work pointer at `+0x58`" — the registration
pass installs the closure trio, and it happens before the submit. It is **who queues work into
`[this+0xc]` / `[this+0x90]` before the driver runs**, because with both zero the driver
increments the in-flight count and returns without ever submitting, and the gate's count
therefore never moves.

The two boolean arms were made honest anyway, as the Captain asked (slot 25 now answers
`false`, its consumer takes its own not-available path). That run's reading is in the
`## Current stop` section, updated with it.

## 17. The launcher, the console profile, and the one hook it needed (2026-12-02, 16:25)

Written while the phone is away, under the Captain's scope: a launcher in front of the
existing `NativeActivity`, then the console profile wired into the loader because a switch
that changes a label changes nothing. Everything below is static or host-side. **Nothing
in this section has run on a phone.**

### What the APK is now

`android:hasCode="true"`. `com.victory.android.LauncherActivity` is the MAIN/LAUNCHER
activity. `com.victory.android.GameActivity` extends `android.app.NativeActivity` and keeps
`android.app.lib_name = victory_android`, so the framework still loads
`libvictory_android.so` and calls `android_main` exactly as before. The subclass exists for
one line: it writes the run's ending in `onDestroy`, which the framework activity cannot
do. A run whose process is killed never reaches it, and the launcher reads that absence as
the crash signal rather than guessing at a cause.

Five screens: **Play** (the summary, a live tunnel probe, the last-run panel), **Settings**
(content source, host/port, reported console, reported resolution with the title's own
frame beside it, safe mode, the two files verbatim), **Overlay** (permission, the two
switches, corner, text size, one toggle per measured row), **Tools** (export report,
capture, the READ_LOGS grant line, forget the last run), **Status** (the port's progress
figure, live RAM / CPU / busiest threads / GPU / frames / worst gap / frame size, the
build).

State has two homes and both existed before this work: `loader.env` and `loader.args` for
everything the loader is told, and `launcher.properties` for what only the launcher cares
about (HUD rows, corner, text size, the run record). `OverlayService` reads the latter,
samples at 2 Hz, and draws a `TYPE_APPLICATION_OVERLAY` window only when `hud.enabled` is
set, so a run with the HUD off is still recorded.

### The console profile is read by the loader

`Probe/loader.cpp` now owns the profile the launcher writes: `ReadConsoleProfile()` reads
`GDK_CONSOLE` once at startup (`series_x`, `series_s`, anything else named and ignored), and
two members answer from it instead of from the phone:

- `XMemGetWorkingSetStatistics` reports the console's title memory as the limit —
  13,824 MiB for Series X (10 GiB GPU-optimal plus 3.5 GiB standard), 7,776 MiB for
  Series S — with the same figures `victory-gpu`'s `Console::title_memory` publishes, so
  the desktop host and this loader tell a title the same thing.
- `GlobalMemoryStatusEx` reports the same figure as the machine's memory, and the page-file
  pair repeats it because a console has no page file.

Neither member uses the phone's RAM any more, which is the point: 11.5 GiB of phone memory
is not what the console the title thinks it is has. **Device type is not applied**: this
loader refuses the registry reads a title would use to ask for it (`RegOpenKey*` answers
`ERROR_FILE_NOT_FOUND`), so there is nothing to answer there. **There is no GPU tier member
in this layer at all.** The console card says both of those per member rather than implying
a switch that covers everything.

The startup line the Captain asked for is now the configuration statement, printed once,
before the image is read:

```
loader: run as Xbox Series X (13824 MiB title memory), content -- remote stream -- local (none), remote 127.0.0.1:7002
```

Any log from now on says which console and which content source produced it.

### The order of the next runs

The console profile is a variable now and the barrier is the thing being measured, so the
first run when the phone returns leaves it **unset** — no `GDK_CONSOLE` line in
`loader.env`, which is the configuration the last run had — and the startup line records
which console it used (Series X, by the loader's own default). If the barrier behaves
differently from the last run, the next run is immediately repeated with `series_x` written
out loud; if that one differs from the baseline, the memory member is causal. The launcher
can express both: **Unset** writes no key at all, a chosen console writes it.

### Resolution: reported honestly, not wired

`GDK_RESOLUTION` is still not read by anything, because the title chooses its own swap
chain and there is no screen-metrics member here to answer (`GetSystemMetrics` is not
implemented, so the title never asks this loader how big the screen is). The card therefore
does what the Captain asked for the fallback: it shows **the frame the title actually
presented**, read-only, beside the setting. That figure comes from the title's own swap
chain description — `CreateSwapChain` reads the width and height out of it — which the
loader now passes with the present signal instead of the window size it happened to make.
If the two disagree, the title's is the real one, and the card says so.

### The one hook into the host

Frame rate, present-to-present jitter and the presented extent cannot be seen from a Java
window. So `apps/victory-android/src/bridge.rs` keeps `LAST_PRESENT_NANOS`,
`MAX_PRESENT_GAP_NANOS`, `PRESENT_WIDTH` and `PRESENT_HEIGHT` beside the existing
`PRESENTS`, set in `on_present`, and exports five `Java_com_victory_android_Native_*`
getters returning `jlong`. They read only. Nothing about what the frame path does changed;
the timings come from the monotonic clock the present heartbeat already stands on.

`Native.available()` loads `libvictory_android.so` lazily, from the launcher as well as
from the overlay. Two consequences: the numbers are zero until a title presents, and **if
the first device run fails to start the game activity, this early load is the first thing
to suspect.** android-activity 0.6.1 defines no `JNI_OnLoad` and `ANativeActivity_onCreate`
is a plain export, so an early `dlopen` should only mean the framework reuses the handle -
but that is a claim to test on the phone, not to assume.

### The screens were captured without the phone

An Android emulator cannot load this APK (it ships arm64 only), so the launcher was also
run as a **UI-only build**: the same Java and resources with `lib/` stripped out and the
package re-signed with the debug key. On a fresh emulator nothing calls the host library,
so the `Native` getters fall back to "unavailable" and Play is disabled for want of a title
file - the screens are otherwise the ones the person will use.

That run earned its keep by finding a real bug: the Overlay screen's **Where it sits** card
was built and populated but never added to the screen, so the HUD's corner could not be
changed at all. Fixed, rebuilt (`verified: the APK carries 20261202T164810Z`), and the
recapture shows top-left/top-right/bottom-left/bottom-right.

Emulator: Android emulator 37.3.10 against `system-images;android-34;google_apis;x86_64`
with WHPX, booted headless, 1080x2400 at density 420. The twelve screenshots and a README
saying what each one shows are in `~/.capy/drive/captain-captain/renders/XBOX-5/`.

### Verified on this machine

- The loader builds and links (`ninja victoryloader`), with no warning from the new code.
- `cargo check --package victory-android --target aarch64-linux-android --release` is clean
  apart from three pre-existing warnings in `render.rs`.
- 20 JVM unit tests pass (`./gradlew testDebugUnitTest`): `SettingsTest` 11,
  `HudLayoutTest` 5, `ProgressTest` 4, no failures. They cover both loader files' round
  trip, comment and unknown-key preservation, the safe-mode key, the two console limits,
  and the HUD's "unavailable" formatting.
- `build_app.sh` printed `verified: the APK carries 20261202T164810Z` and the packaged APK
  reports `launchable-activity: com.victory.android.LauncherActivity`, label `Victory`,
  carries `assets/progress.properties`, and its `lib/arm64-v8a/libvictory_android.so`
  exports all five JNI getters.

### Not verified

- No device run. The build script's install line failed with `no devices/emulators found`,
  which is the expected outcome while the phone is away.
- Whether the phone grants `SYSTEM_ALERT_WINDOW`. Without it the service records the run
  and draws nothing, by design.
- `READ_LOGS` is declared, not held: the export writes the logcat lines this app may read
  on its own and says so; the grant command is printed in Tools and inside the report.
- GPU load is shown only when `kgsl/gpubusy` or `kgsl/gpu_busy_percentage` answers, with
  the node named beside the number. Where neither exists it reads unavailable.
- The console profile's effect is a claim about this loader's two members, checked by the
  startup line and by `XMemGetWorkingSetStatistics`'s own log line on the next run.

### The limits, said in the UI

The capture button saves the launcher's own window and says on the card that the title's
surface would need a capture session this app does not open. There is no latency row,
because input does not reach the title yet and a number there would be invented. Safe mode
turns off the HUD and the service and writes `GDK_SAFE_MODE=1`, and deliberately leaves
loader diagnostics already in `loader.env` alone - the card says that too.

The first phone session should run `docs/launcher-checklist.md` by eye and
`scripts/launcher-acceptance.sh --install` for the persistence and screenshot proof.

**The bring-up stop is unchanged: section 16's barrier.** Nothing here touches it.

### The GDK archive route (06:20) — attempted, not yet productive

`2026.10-GDKX-10.0.26100.9661.ZIP` holds no headers directly: 192 entries, all
installers (119 `.cab`, 42 `.vsix`, 15 `.msi`, 6 `.appx`, 6 `.exe`). The `.vsix`
payloads list nothing matching `xgameruntime`, the `.msi` files carry only their own
streams (`!Media` 28 bytes, `!File` 60 bytes — opaque binary, no cab name in `strings`),
and extracting the 5.25 GB of cabs with 7-Zip yields `Files: 0` from the ones tried.
So the slot names are **not** reachable by cheap listing; reading them would need the
MSI table streams parsed properly first.

Decision: derive the nine slots from their **call sites** instead — `0x55Dxxxx`, the
title's own platform layer, where the arguments and the use of the result name the
contract. That needs no external resource and is the same method that has worked all
night. The archive stays on disk, unused, if the table route is ever wanted.

### The nine refusals, read from their call sites (06:40)

Every refused call is the same shape: a thin wrapper in the title's platform layer does
`mov rax,[rcx]` (the object), `mov rax,[rax+8*slot]`, `call 0x56A2070` (the dispatcher),
records the result, then calls `[rax+0x10]` (slot 2, the reference release) and returns.
So the slot number is the vtable offset divided by eight, and each wrapper hands the
HRESULT straight back to *its* caller, which tests it with `js`.

| slot | vtable | callers | arguments at the call |
|---|---|---|---|
| 3 | +0x18 | `0x55E001F`, `0x55DD2B8` | `rdx`, and `r8` at one site |
| 4 | +0x20 | `0x55DCE56`, `0x55E0087`, `0x55E0A07`, `0x55DEB5B` | `edx`, `r8` |
| 9 | +0x48 | `0x55DCED0` | `rdx` |
| 13 | +0x68 | `0x55DD883` | `rdx`, `r8`, `r9` |
| 14 | +0x70 | `0x55DD90C` | `rdx`, `r8d`, `r9` |
| 15 | +0x78 | `0x55E0E7D`, `0x55DD98B` | `rdx`, `r8` |
| 25 | +0xC8 | `0x55DDC3A` | `rdx`; **returns a bool** (`mov bl, al` … `mov al, bl`) |
| 33 | +0x108 | `0x55DCDCB` | `rdx`, `r8`, `r9`, stack arg |
| 39 | +0x138 | `0x55E06FA` | `rdx`, `r8d`, `r9`, stack arg |

Two facts that decide the work:

- These are methods of the **`QueryApiImpl` object itself**, not of the per-api
  interfaces the loader names `xgameruntime.Api29.<id>` — so they belong to the runtime
  library's own surface, which is why the loader already answers some of them by number
  (12 hands out a handle, 29 answers a query for an interface, 4 once answered the
  build configuration).
- The wrappers **return the HRESULT to their callers**, and those callers branch on
  `js`. An E_NOTIMPL is therefore not inert: it steers the platform layer down its
  failure path. Slot 25 is the cheapest honest target of the nine — it returns a
  boolean, so its contract is a yes/no fact about the runtime rather than a behaviour.

**Next:** rank by what each wrapper's caller does with a negative result, implement the
smallest honest success (slot 25 first if its question can be answered truthfully),
then rerun with `GDK_FUTEX_PROBE=1` and **no** `GDK_INVOKE_COMPLETION`, capturing
whether `0xABCD238` gets written as well as whether the gate closes — a run where the
gate closes and the head stays null would mean one symptom cleared and not the cause.

### Slot 25 read to its consumer, and the trap in every boolean slot (07:10)

The wrapper at `0x55DDBE8` takes one argument in `rcx`, saves it, sets its default answer
to **false**, looks an object up by the interface id at rva `0x5F41040` (`lea rcx,[rip +
0x963429]` → `0x5F41040`, the same id the loader hands out a handle for at slot 12), and
if the lookup succeeds calls slot 25 on it and returns its boolean. Three callers consume
it, and two of them branch on it:

```
0x55f63c0  test al, al
0x55f63c2  jne 0x55f63d3          ; true  -> carry on
0x55f63c9  mov eax, 0x800701ab    ; false -> an error, returned to the caller
0x5613a4c  test al, al
0x5613a4e  je 0x5613a8a           ; false -> a different path
```

So slot 25 is a **predicate over that interface** — "is it initialised/available" — and a
false is not inert: one caller turns it into `0x800701AB`.

**The trap, and it matters for all nine:** a boolean slot answered with E_NOTIMPL
(`0x80004001`) returns `AL = 0x01`, so the title reads **true**. Every boolean slot we
refuse is currently saying "yes" by accident. An honest implementation therefore only
ever changes the answer from true to false — it cannot make a false into a true — so
implementing it *narrows* what we claim, which is the safe direction.

**What an honest answer needs, and why it is not available yet:** the predicate is about
the object obtained for interface `0x5F41040`, and nothing in the image names that
interface (its guid appears once, in an array; the descriptor at `0x5F42E00` holds
offsets, not a name). Answering `true` is what we do already; answering `false` would be
a new claim we cannot defend either. **This slot is left as it is, with the reason
written down**, and the next slot is read the same way.

### The nine slots: what each consumer asks (07:40) — the bool audit is complete

Read from the wrapper's own tail (how it treats the result) and the wrapper's callers.
`mov ebx, eax` means the method returns an **HRESULT**; `mov bl, al` means it returns a
**bool**.

| slot | vtable | returns | wrapper callers | consumer behaviour |
|---|---|---|---|---|
| 3 | +0x18 | HRESULT | `0x55E001F`, `0x55DD2B8` | pass-through to its own caller |
| 4 | +0x20 | HRESULT, **and bool at one site** | `0x55DCE56`, `0x55E0A07`, `0x55DEB5B` (HRESULT); `0x55E0087` (**bool**, `mov bl, al`) | the bool site carries the answer into `al` and returns it |
| 9 | +0x48 | HRESULT | `0x55DCED0` | pass-through |
| 13 | +0x68 | HRESULT | `0x55DD883` | pass-through |
| 14 | +0x70 | HRESULT | `0x55DD90C` | pass-through |
| 15 | +0x78 | HRESULT | `0x55E0E7D`, `0x55DD98B` | pass-through |
| 25 | +0xC8 | **bool** | `0x55DDC3A` | false → `0x800701AB` at `0x55F63C9`; false → alternate path at `0x5613A4E` |
| 33 | +0x108 | HRESULT | `0x55DCDCB` | pass-through |
| 39 | +0x138 | HRESULT | `0x55E06FA` | pass-through |

**Only two boolean sites exist among the nine: slot 25, and slot 4 at `0x55E0087`.** Those
are the only places where our refusals are asserting a capability rather than reporting a
status, and both currently assert **yes** via `AL = 1` of `0x80004001`.

**The one change worth making, and why it is not a new claim:** for slot 25, answer
`S_OK` with `AL = 1` explicitly, and say in the comment that the object for interface
`0x5F41040` is one this loader hands out, so "available" is the same statement stated on
purpose rather than the low byte of a refusal. Non-boolean consumers of the same slot
would then see `S_OK` instead of `E_NOTIMPL`, which is the truthful status. Not yet
written into the loader — it is a small edit that wants a verifying build, and the next
step is one level up for the eight HRESULT slots.

**What each of the eight asks is still one read away:** their wrappers are pass-throughs,
so the question is what the *wrapper's* caller does with a negative — the same read that
paid off for slot 25. In ranked order, slot 4's bool site first (it is a capability
assertion), then 13/14/15 (three-argument calls, likely a startup sequence), then 3/9,
then 33/39.

## 16. The nine refusals read from their callers; and one factory behind both symptoms (2026-12-02, 14:30)

**Correction (00:05):** the paragraph below that says the driver "skips the work call because
`+0x58` is the base no-op" conflates the vtable slot with the instance field. Section 18 has the
full call site: the slot is a predicate cached at `+0x70`, and the park is the container's work
lists being empty. The recursion below stands; that one sentence does not.

Static only. No device run: the phone is away until the person returns and the machine
is being rebuilt with 32 GB. Everything below is from the title's executable plus
`diag1.log`, and every address is in rva space.

### What the nine refusals are, exactly

The 29 refusals come from **fourteen distinct wrapper functions**, not nine, because the
same vtable offset means a different method on each interface. Each wrapper does the
same three things: `0x55DE048(clsid, iid, &object)` (the helper that calls the
`QueryApiImpl` export through a global function pointer), then `call [object->vtable+8*slot]`
through the dispatcher `0x56A2070`, then slot 2 to release. So the *slot* is an offset,
and the interface is the `(clsid, iid)` pair the wrapper passes:

| refused as | wrapper | off | ids at rva | arguments the wrapper forwards |
|---|---|---|---|---|
| slot 3 | `0x55DFFC8` | +0x18 | `0x5F41150`/`0x5F41160` | `(0x21, ptr)` |
| slot 3 | `0x55DD264` | +0x18 | `0x5F41070`/`0x5F41080` | `(ptr)` |
| slot 4 | `0x55DCDFC` | +0x20 | `0x5F41020`/`0x5F41030` | `(DWORD, ptr)` |
| slot 4 | `0x55E0044` | +0x20 | `0x5F41150`/`0x5F41160` | none; **returns a bool** |
| slot 4 | `0x55E09A0` | +0x20 | `0x5F411E0`/`0x5F411F0` | `(DWORD, ptr, ptr)` |
| slot 4 | `0x55DEAF4` | +0x20 | `0x5F410F0`/`0x5F41100` | `(DWORD, ptr, ptr)` |
| slot 9 | `0x55DCE7C` | +0x48 | `0x5F41130`/`0x5F41140` | `(ptr)` |
| slot 13 | `0x55DD820` | +0x68 | `0x5F41040` | `(a, b, c)` |
| slot 14 | `0x55DD8B0` | +0x70 | `0x5F41040` | `(a, DWORD, c)` |
| slot 15 | `0x55DD938` | +0x78 | `0x5F41040` | `(src, out)` |
| slot 15 | `0x55E0E30` | +0x78 | `0x5F41170`/`0x5F41180` | `(out)` |
| slot 25 | `0x55DDBE8` | +0xC8 | `0x5F41040` | `(out)`; **returns a bool** |
| slot 33 | `0x55DCD58` | +0x108 | `0x5F41110` | `(a, b, fn, ud)` |
| slot 39 | `0x55E0684` | +0x138 | `0x5F41150`/`0x5F41160` | `(DWORD, DWORD, ptr, ptr, stack)` |

**A structural fact the loader does not honour.** Every one of these arrives on the
object the `QueryApiImpl` *export* returns, and that handler (`loader.cpp`, `name ==
"QueryApiImpl"`) builds a fresh 48-slot object per call and records nothing about the
`(clsid, iid)` it was asked for. So four different methods that all live at `+0x20` are
answered by the single "slot 4" decision, and the same holds at `+0x18` and `+0x78`. An
honest table keys on the pair, not the offset. The pair is available: it is `Arg(State,0)`
and `Arg(State,1)` at the export.

### One row per refused method

"Honest answer" is what the contract would be if we implemented it; "can we give it" is
whether this loader has any basis for the answer.

| method | what the caller asks (site) | honest answer | can we give it |
|---|---|---|---|
| `+0x18` @`0x5F41150` | apply mode `0x21` with a caller buffer, only after `+0x20` said yes (`0x1CE6E9F`, `0x2237739`) | a status for a mode we do not implement | no — `E_NOTIMPL` is truthful |
| `+0x18` @`0x5F41070` | fill a record at `this+0x50` whose first dword the caller then uses as a **length** (`0x3DDA569`) | a product/title identifier record | no — inventing a length would size a buffer |
| `+0x20` @`0x5F41020` | `(0, &local)` and the return is **compared to 1** (`0x5A38971`); `(0,0)` with the result discarded in an adapter scan looking for type `0x78` (`0x2481D68`) | an enum, not a status; `1` selects the generic path | no — any value we return is a platform claim |
| `+0x20` @`0x5F41150` | **bool capability** over the interface whose `+0x18` we refuse (`0x1CE6E87`, `0x2237724`) | false | yes — and now answered on purpose (below) |
| `+0x20` @`0x5F411E0` | `(0x100, buf, &out)` once, behind a static guard (`0x28D0E1E`) | load a 0x100-byte configuration | no — a success here would be read out of an unfilled buffer |
| `+0x20` @`0x5F410F0` | `(0x20, buf, &out)` and the buffer is compared to XOR-built `"RETAIL"/"CERT"/"RKTR.99"/"CERT.DEBUG"` (`0x3DDA597`) — **already answered** | the build configuration | yes, and it is: `CERT.DEBUG`, once per run in `diag1.log` |
| `+0x20` @`0x5F410F0` | `(0x10, buf, NULL)` then `strlen(buf)` (`0x5614A91`), and `(0x10, buf, &out)` with the result tested (`0x221419B`, `0x22297ED`) | a 16-byte device/console identifier | no — an identifier we do not have |
| `+0x48` @`0x5F41130` | construct in place at `&this[0xa0]` when that field is null (`0x5A75F99`) | initialise a subsystem we do not have | no — the caller already treats the failure as "not started" |
| `+0x68` @`0x5F41040` | `(a, b, c)` from one function only, `0x5613AB1` | part of a get-or-create sequence | no |
| `+0x70` @`0x5F41040` | `(object, 0, &out)` from the same function, `0x5613AA2` | produce something from the object | no |
| `+0x78` @`0x5F41040` | `(src, &out)` — a **reference copy**: nine callers, every one `out = 0; if (src) copy(src, &out)` | duplicate a reference | no — there is no object model to reference-count |
| `+0x78` @`0x5F41170` | fill a 0x20-byte status struct; the caller tests `state - 3 < 2` (`0xF9D9A`) or a byte at `+0xC` (`0x18E726D`) | a run-state value | no — any value would assert a state |
| `+0xC8` @`0x5F41040` | `(out)`; true fills an object, and `0x55F63BB` returns `0x800701AB` on false | "the object exists" | yes — see below |
| `+0x108` @`0x5F41110` | `(handle, this, &callback_in_image, &userdata)`: a **registration** (`0x5925827`) | register a callback we would never call | no — accepting a callback we never invoke is the worse lie |
| `+0x138` @`0x5F41150` | `(1, 0, ptr, …)`; reached indirectly, the wrapper has no static caller (`0x55E06FA`) | unknown | no |

**13/14/15/25 are one sequence, confirmed.** All four are consumed from one function,
`0x5613950`: slot 15 copies an existing reference into `out`; if that yields nothing,
slot 25 asks for an object into `out`; if that succeeds, slot 14 is called `(object, 0,
&tmp)`; and slot 13 is called last with `(tmp, tmp, out)`. It is a **get-or-create with a
cached fast path**, which is why slot 15 appears nine times on its own in the small
`0x5613xxx` copy helpers.

### The one factory behind both symptoms

This is the part that changes the plan in section 15. The object that parks `[00]` and the
bss head the thread faults on are **created, published and initialised by one function**.

```
0x5BF0B10  the factory (its only caller is 0x21B8A58, inside 0x21B8960)
   allocate 0x638
   0x1DECCB0(that)                  ; the container's constructor
   [0x9844898] = that               ; the container's only global -- the only store
   return 0x1DECC30(that)           ; tail jump: the one-time pass
```

`0x1DECC30` takes a once-guard through `gs:[0x58]` (`0x1416F0`) and calls **`0x5B41260`**, a driver of about a
hundred registrar thunks (`0x5B416E0`, `0x5B41730`, … `0x5B42310`, …). Two of those
thunks are the ones this file's two symptoms live in:

```
0x5B41411 -> 0x5B46260   builds a closure { &captured, 0x21B8F70 }   ; the 0xABCD238 writer
                         wraps it with 0x1C86590
                         inserts it into the container's own map at +0x628/+0x630 (0x1B8E670)
0x5B4154E -> 0x5B47FF0   builds the closure { &captured, 0x21C3B60 }   ; the gate's release
                         (section 14's 0x1D674F0 -> 0x1C86590 -> 0x5C8E2C0 into object+0x50)
```

So the initialiser that fills `0xABCD238` is registered **inside the same 0x638-byte
container whose gate is at `+0x5A0`**, in the same one-time pass that installs that
container's release. The gate's release is only reachable through `object+0x50`, which
the wait body calls after the gate opens — and the head's initialiser is in a map whose
only two accesses I can find are the insert at `0x1B8E670` and the teardown at
`0x21B8C80`, which walks the map only to zero keys and free the array.

**That is "one cause seen twice", and it is not the nine refusals.** No refusal's caller
has a static edge to `0x5BF0B10`, `0x5B41260`, `0x21B8F70` or `0x21C3B60`: the consumers
listed above are the whole set, and they sit in `0x24xxxxx`, `0x28xxxxx`, `0x3Dxxxxx`,
`0x5Axxxxx`, `0x5613xxx` and `0x22xxxxx` — none of them in the container's class or in
the responder class. The four `ReleaseSemaphore` posters (`0x55E8BDD`, `0x55E904F`,
`0x55E9349`, `0x55E945D`) are worker-thread procedures reached by `lea` from thread
creation (`0x55E88BD` passes `0x55E8B00` to `CreateThread`-shaped calls), and nothing in
the nine callers starts a thread.

**What is not found, stated plainly:** the code that walks `container+0x628` and invokes
what it holds. The map is a hash table keyed by `entry->[0xdc]`, sized `+0x628` (power of
two) with the array at `+0x630`, entries 16 bytes; `0x5B46260` does two lookups by id
(`0xCE520BE7`, `0x198352B0`) through `0x1549B40` *before* it inserts, so an id-keyed
lookup-and-invoke exists somewhere. Finding it is the next static question, and it is a
better one than the slot table: it is the missing executor both symptoms wait on.

### Landed, built, not run

Two arms in `Probe/loader.cpp`, both in the `IsHleObjectKind` block. Build: `ninja
victoryloader` in `.scratch/fex/build-bridge`, green, `libvictoryloader.so` carries both
new log strings. Backup `~/.capy/work/bringup-backup/loader-1430-slots25-4.cpp`.

1. **slot 25 -> true, on purpose** (`*result = 1`), as the handover specified. Logs
   `QueryApiImpl slot 25 predicate -> true`.
2. **slot 4 -> false, only from return address `0x1455E0087`** (`*result = 0`). Logs
   `QueryApiImpl slot 4 capability predicate -> false`. It is keyed on the caller because
   a blanket `0` at slot 4 would turn the `(0x100, buf, &out)` configuration read at
   `0x28D0E1E` into a success over an unfilled buffer; the bool site is the only slot-4
   caller whose answer is a boolean.

**The slot-4 change cannot change the run, and that is checked, not assumed.** `0x2237720`
returns true only if its own `+0x18` call also succeeds (`mov al,1; test ecx,ecx; jns`;
else `xor eax,eax`), and `0x1CE6E20` only leaves its early return if that same call set
`[rsi+0x71]` — which it cannot while `+0x18` answers `E_NOTIMPL`. Both consumers reach
the same branch either way. What does change in the next log: the four `slot 25
unimplemented` lines and the two `slot 4 unimplemented, from 0x1455e0087` lines are gone,
replaced by two and two new lines — a free check that the new build is the one on the
phone.

### For the next session

- The run sequence in the handover stands unchanged, and `0xABCD238` being written is
  still the deciding measurement. The two new log lines are how to confirm the build.
- After that: the driver's `cmp rdx, 0x503F490` skip, below. The id-keyed walk of
  `container+0x628` was the wrong lead: the map is a component registry and the dispatch
  is a dirty-bit and callback-array scheme.
- Do not change what the other seven refusals answer without a run in between: they are
  all truthful refusals of subsystems this loader does not have, and a value returned
  from any of them would be a claim about the platform, not about us.

### Correction, and the sharper cause (15:10)

Chasing the invoker of the registered closures turned up two mistakes in the reading above,
both worth having before anyone builds on it.

**The map at `+0x628`/`+0x630` is a component registry, not a callback list.** Every
registrar builds a four-qword closure `{captured, fn, destroy, deleter}` and wraps it with
`0x1C86590(closure, id)`, which is the **component constructor** (it calls `0x12EC210` for
the container, then `0x258D750` to build the object, and copies the component's state into
the per-component record). The wrapped object is then stored in the map under `[obj+0xdc]`,
which is that `id`. Other registrars *acquire components by name* with
`0x1549B40(map, id)` - `0xB8D56EB` (the bss initialiser's id) at `0x5B457A5` and
`0x5B483FE`, `0xCE520BE7` at six sites, `0x198352B0` at seven, `0x672FD9D1` (the gate
release) at seven including `0x14191A`, outside the registrar cluster. So the ids are the
title's own subsystem names and the map is a service locator.

**`0x13EC8B0` is not a release, it is a registration** - it tail-jumps to
`0x1903010(container->list[last], obj, flag)`, and `0x1903010` appends the object to that
component's callback array: record at `0x4F2E340([component+0x80] -> +0x20, [component+0x88])`,
array `+0xF00`, count `+0xF08`, capacity `+0xF0A`, flags `+0xF10`/`+0xF14`, and
`[component+0xF6] = 1` marks "has callbacks". So the registrar pattern is
`create component -> register it as a callback of the subsystem being built -> mark it dirty`,
and `0x12EC180(kind, a, b)` is `0x12EC230`, which only sets bit `kind` in that component's
dirty-flag bank (`shlx r10, 1, kind`; banks at `+0x00`, `+0x40`, `+0x80`, `+0xC0`, `+0x100`,
`+0x140`, then a second copy at `+0x180`..). Nothing there invokes anything either.

**What actually blocks the gate, in the code, and it is not a missing consumer.**
`0x21B8BAC` submits *the container itself*:

```
0x21b8bac  mov ecx, 1
0x21b8bb1  call 0x4da28d0
0x21b8bb6  lock inc dword ptr [rsi + 0x608]     ; gate count += 1
0x21b8bbd  mov rcx, rsi                          ; the argument to the driver
0x21b8bc6  jmp 0x509b3e0                         ; driver(container)
```

and the driver runs the item's *own* slots, with an explicit skip for the base defaults:

```
0x509b3f9  if ([this+0x1c]) goto 0x509b707       ; drain-queue path
0x509b407  if ([this+0x48]) goto 0x509b6e4       ; in-flight: lock xadd [this+0x48],0x80000000
                                                 ;            then call 0x1784d0([this+0x50]) <- the release
0x509b412  if ([this+0xb0] == 0) return
0x509b420  lock inc dword ptr [this + 0x48]      ; one operation in flight
0x509b42b  rax = [this]; rax = [rax+0x38]; cmp rax, 0x509B9B0; jne 0x509b7a8
0x509b445  call 0x509b9b0                        ; prepare
0x509b456  rdx = [rax+0x58]                      ; the work function
0x509b45f  cmp rdx, 0x503F490; je 0x509b469      ; base default -> do not call it
0x509b467  call rdx
```

The container's vtable entry `+0x58` (slot 11) is exactly `0x503F490`, which is
`xor eax, eax; ret` - the base no-op. So the driver increments "one operation in flight",
finds no work function to call, and returns. `[this+0x48]` stays 1, nothing ever calls
`[this+0x50]` (the release) from inside the driver, and the gate's count stays at 1 with no
outstanding work that could complete it. That is the whole stall: **the counted operation
has no work function, so its own release is unreachable until a second submit, and
`0x21B8BB6` is the only submit site in the image.**

Two consequences worth stating: the release *is* reachable by design - `0x509b6e4` calls
`[this+0x50]` when a second submit arrives while one is in flight - and the object that
carries the real work function is not the container: a derived class overriding `+0x58` is
what the driver expects, and this object has the base vtable at that slot.

### The vtable family, and what the parked thread is actually doing (15:40)

The `.rdata` scan the Captain asked for, run with the image base included
(`0x14509B9B0`, not `0x140509B9B0` - the off-by-`0x145000000` typo returns zero hits and
looks like "no such class"):

- **24 vtables** in `.rdata` have `+0x38 = 0x509B9B0`, the prepare slot the driver calls.
- **17 of them**, the container's `0x6186300` among them, have `+0x58 = 0x503F490`, the
  base no-op.
- **7 have a real `+0x58`**: `0x61867F0`, `0x62E3F50`, `0x630A370`, `0x651C9A0`,
  `0x651CA30`, `0x6546B40`, `0x6546BD0`. Read, they are **module init thunks**, not queue
  work: `0x21C6DB0` is 13 bytes (`rax = [rip+…]; mov al, [rax+0x6F9]; ret`, a singleton
  flag), `0x60EC20` and `0x7A95F0` are `sub rsp,0x28; call <init>; ret`, and `0x1DD990`
  and `0x2097650` are both `cmp byte [rip+…], 0; jne; call 0x4F7B6A0` guard-and-init.

So `+0x58` means "this module's own initialiser", and the container has none because it
has no initialiser of its own. **"The derived object was not submitted" is not the
answer** — the submitted object is not a module at all.

What it is, is the whole story in eight instructions. `0x21B8960` does the barrier's
entire lifetime in one function:

```
0x21b8a58  call 0x5bf0b10            ; container = the factory's container
0x21b8a5d  rcx = [0x9844898]
0x21b8a64  call 0x21b8b20            ; submit(container): inc gate at +0x608, jmp driver
0x21b8a69  rcx = [0x9844898]
0x21b8a70  call 0x21b8bd0            ; park(container): the futex wait [00] is inside
0x21b8a75  call 0x21b8c80            ; destroy(container)
```

**Does anything make `+0x58` real after construction? No.** Asked and answered with two
scans, because a shipping game does not ship a barrier that deadlocks and a vtable patched
at runtime was the best remaining explanation:

- The container's vtable `0x6186300` is materialised by exactly **one** `lea`
  (`0x1DECCE6`) and written by exactly **one** store (`0x1DECCFC`, in the constructor at
  `0x1DECCB0`). No other site in the image produces that address.
- Across all 140 functions that load the container global, exactly one store of an
  `.rdata`-sourced value into `[object]` exists: `0x21B89F4`, and it is the tail of a
  `new(0x20)` at `0x21B89CE` whose result went into `rsi` at `0x21B89E2` - it writes a
  static descriptor into a fresh 0x20-byte allocation, not into the container.

So the container's `+0x58` is `0x503F490` from construction and stays that way. The
family scan says the same thing from the other side: 17 of the 24 classes that share
`+0x38 = 0x509B9B0` keep the base no-op at `+0x58`, so "no initialiser of its own" is the
normal case for this family, not an accident on this object.

That leaves the barrier's own completion to come from *outside* the thread that waits -
a worker, or a callback the platform layer owes it - and the run's thread table is the
cheap measurement that settles which. Nothing so far ties it to the nine refused
`QueryApiImpl` slots, and the thread table is what would show it if the tie is real.

**The thread parked at `0x258DB70` is inside the title's one-shot module-initialisation
barrier**: create the container, count one operation, wait for it, then tear the container
down. The ring the park drains afterwards (`[entry+0x81]` per entry) is that queue of
initialisers. So the deadlock is self-contained on that thread and needs no hidden consumer *inside*
the barrier: it counts an operation whose completion the barrier itself would only deliver
after the wait returns, and the wait is the thing being failed. The completer has to come
from outside, and the paragraph above rules out the object's own vtable as the source. The three ways out are all
structural - the operation should be completed by a worker (no thread ever takes it), the
count should not have been taken (`0x21B8BB6` is the only submit site), or the object's
`+0x58` should have been a real initialiser (it is the base no-op by design).

The invoker question therefore has an answer, and it is not a walk of the map: components
are invoked through the per-subsystem callback array at `+0xF00` when the subsystem's dirty
bits are processed, and the pump that walks it is not in the registrar cluster. The gate is
the nearer cause and it is now down to one comparison.

### The honest baseline, run on the phone (19:57)

`GDK_FUTEX_PROBE=1` only, no completion switch, 60 s, APK `20261202T235157Z`. The four
measurements the handover named:

1. **The gate does not close.** `[00]` is parked at the last thread table exactly as
   before: `WaitForSingleObject(0x322) from rva 0x258dba6, INFINITE, handle released 0
   times` — the same site, a fresh handle number, zero releases across the whole run.
2. **The probe row reproduces the decode**: object `0x65dff2d9f0`, `[obj] 0`, `fn+0x50`
   = `0x21b8f00`, `state+0x68` = `0x8e7cb2fc00000001` — the count is **1**, one operation
   outstanding, as on every previous run.
3. **`0xABCD238` is therefore never written.** Its writer lives downstream of the
   operation the gate counts; with the gate closed it is unreachable. That is the
   measurement the Captain asked for, and it says the bss head is a *symptom* of the
   uncompleted operation, not a second independent fault.
4. **The frame path is healthy and unchanged**: 63 non-empty drains, fps 60.8 (the panel
   is running at 60 now), and the content server moved 0.418 GB over 5,146 requests.

Two guest signal-11s appeared on other threads (host 13190 at `0x7258a78000`, 13134 at
`0x6649360f35`), neither on `[00]`; they are pre-existing and not part of this chain.

**Conclusion:** the gate is not nudged by anything in the current build, and the title
cannot reach the registry init while it is closed. The next step is a *real* completion —
the closure at `0x1D674F0` invoked by whoever is supposed to invoke it — not another
nudge from the host.

## 15. Overnight: what the init actually asks for (2026-12-02, 06:00)

**The created-but-never-started thread hypothesis is refuted.** The diagnostic run made
42 `CreateThread` calls and the last thread table lists 43 slots, `[00]` through `[42]`,
every one with a live host thread id and almost all parked inside an import. Nothing is
created and left unstarted, so the init is not missing because its thread never ran.

**Neither is the storage queue refusing anything.** `IDStorageQueue` is called 43 times
and there is not one "unimplemented" for it: `EnqueueRequest` copies and expands the
chunk, and `IsComplete` answers complete. The refusals in the run are:

```
43 d3d12.Device            (optional features, expected)
29 xgameruntime.QueryApiImpl
 2 d3d12.Resource
 2 GameInput
```

**The runtime refusals are the interesting set**, and their callers name the subsystem:
every one comes from `0x55Dxxxx`–`0x55Exxxx`, the title's own platform layer — the same
region whose four `ReleaseSemaphore` posters never execute.

```
slot 4  x6   0x1455dce56, 0x1455e0087, 0x1455e0a07, 0x1455deb5b
slot 3  x4   0x1455e001f, 0x1455dd2b8
slot 25 x4   0x1455ddc3a
slot 15 x3   0x1455e0e7d, 0x1455dd98b
slot 14 x3   0x1455dd90c
slot 13 x3   0x1455dd883
slot 9  x1   0x1455dced0
slot 33, 39  0x1455dcdcb, 0x1455e06fa
```

So the layer that must complete the gate is **running and calling into us**, and we
answer nine of its methods with E_NOTIMPL. That is the next place to look: identify what
each slot means from its call site's arguments, and implement the ones the init path
needs — honestly, not by turning E_NOTIMPL into S_OK behind a global switch.

**Order of work for the rest of the night:** (1) identify slots 3/4/9/13/14/15/25/33/39
from their call sites; (2) implement the ones whose contract can be honoured; (3) rerun
with `GDK_FUTEX_PROBE=1` and no `GDK_INVOKE_COMPLETION` and watch whether the gate
completes on its own; (4) only then look at the menu.

## 14. The gate is complete, and nothing calls its release (2026-12-02, 04:40)

Static only, no device. The object from section 13 is a **completion queue**:
a 0x638-byte singleton made by the factory at rva `0x5BF0B10`, holding a ring of
16 entries of 0xa8 bytes (base at `+0x588`, length at `+0x590`/`+0x592`, head at
`+0x598`, tail at `+0x59C`, modulo at `+0x59E`), the event at `+0x610`, a callback
slot at `+0x600`, and the gate at `+0x5A0` whose count word is `+0x608`.

**Submit** — one site in the whole image, and it is the container's own class:

```
0x21b8bac  mov ecx, 1
0x21b8bb1  call 0x4da28d0
0x21b8bb6  lock inc dword ptr [rsi + 0x608]     ; one operation outstanding
0x21b8bc6  jmp 0x509b3e0                        ; the operation driver
```

**Park** — `0x21B8BD0` is the consumer: `add rcx, 0x5a0; call 0x258db70` (the site
section 13 hooked), then it drains the ring, calling each entry at `[entry+0x81]`.

**Release** — nine instructions at rva `0x21C3B60`, and the only code in the image
that decrements this gate:

```
0x21c3b64  mov rax, qword ptr [rcx]                ; the gate, through a pointer-to-pointer
0x21c3b67  mov ecx, 0xffffffff
0x21c3b6c  lock xadd dword ptr [rax + 0x68], ecx   ; count -= 1, old value in ecx
0x21c3b71  cmp ecx, 0x80000001                     ; count was 1 with a waiter parked
0x21c3b77  jne 0x21c3b82
0x21c3b79  mov rcx, qword ptr [rax + 0x70]
0x21c3b7d  call 0x5930                             ; SetEvent(the event at +0x70)
```

Image-wide there are exactly **two** lock-prefixed operations on `[reg + 0x68]`:
this release and the park at `0x258DB94`. So the gate is one incrementer, one
parker and one releaser, and all three are now named.

**What answers the question "what completes the operation":** `0x21C3B60`, called
on the gate. **It is never called**: no `call rel32` in the image targets it —
it is reached only indirectly, and the run proves it is never reached, because the
count stayed 1 and the `0x80000001` state that triggers the `SetEvent` never
occurred. The operation driver at `0x509B3E0` (a 0x4AD8-byte stack frame, state at
`+0x1c`/`+0x48`/`+0xb0`, `mov byte [rsi+0xc1], 1`) is where the completion has to
come from, and it calls nothing in the platform layer (`0x55Exxxx`) except the
stack-probe helper `0x5647140`; its one task-region call is `0x4DA40E0`.

**The `+0x590 = 0x100010` hypothesis is refuted.** It is not a "work is queued"
state: both halves are `0x10`, it sits immediately before the ring's head, tail and
modulo, and the teardown reads `word [+0x592]` as the count to free alongside the
base at `+0x588`. It is the ring's geometry — sixteen entries — and the queue state
is the head/tail pair, not a flag.

**What is left:** the indirect route into `0x21C3B60` (which vtable slot or stored
function pointer the operation driver would call), and whether the title skipped
that call because an earlier platform call reported nothing to do.

**Where the release pointer lives (04:55).** The absolute address `0x1421C3B60`
appears **nowhere** in the image: no stored qword, no vtable entry, no rel32 call,
no thunk. The only reference to it is a 32-bit entry in the exception directory
(`.data`, function start `0x21C3B60` / end `0x21C3B89`), which is not a dispatch
table. Exactly one instruction materialises it, and the shape explains why:

```
0x1d674fa  lea rax, [rsp + 0x28]        ; room for the captured argument
0x1d674ff  lea rcx, [rsp + 0x50]        ; a four-qword closure
0x1d67504  lea r9, [rip + 0x45c655]     ; = 0x21C3B60, the release
0x1d67515  mov qword ptr [rax], rdx     ; capture rdx
0x1d67518  mov qword ptr [rcx], rax     ; closure[0] = &captured
0x1d6751b  mov qword ptr [rcx + 8], r9  ; closure[1] = the release  <== invoke slot
0x1d67534  call 0x1c86590               ; wrap it into an object
```

So the completion is a **deferred callback**: a small closure whose invoke slot is
the gate's release, built at rva `0x1D674F0`, handed on to `0x1c86590` and then
`0x5c8e2c0`. Nothing invokes it in this run, which is exactly what the runtime shows
— the count stays 1, the `0x80000001` state never occurs, and the event is never
signalled. The static half of the chain now reads end to end: **submit increments
the gate and starts the driver; the driver is wrapped in a completion closure whose
invoke slot is the release; nothing runs that closure.**

**What `0x5c8e2c0` does with the closure (05:00).** It does not hand it to a queue;
it unwraps it in place:

```
0x5c8e2e1  test rdx, rdx
0x5c8e2ee  call qword ptr [r14 + 0x10]      ; invokes closure[0x10] immediately
0x5c8e2f2  mov rax, qword ptr [r14 + 8]
0x5c8e2f6  mov qword ptr [rbx + 0x50], rax  ; installs closure[8] = 0x21C3B60 into object+0x50
```

So there is **no platform-owned queue in this path**: the release is installed into an
object's `+0x50` hook slot and invoked by whoever calls that slot. The wait body calls
its own object's `+0x50` (`0x258dc1a`), but only *after* the gate opens — so the
dependency is circular by construction, which is exactly why the count stays at 1.
Whether the object at `rbx` here is the container or the gate object itself is not
proved; the address was not captured. The answer that matters stands: nothing consumes
the completion, and no dispatcher was asked to.

**The diagnostic (written and built, not run).** `GDK_INVOKE_COMPLETION=1`, off by
default, is a measurement and says so in its own log line. When set, the futex probe
cave clears the first gate count it meets — the release arithmetic of `0x21C3B60` with
the operation it counts left undone — and writes the pre-decrement count to its own
slot so the log can report what the title believed. It fires once, then disables itself:

```
0x150000337  cmp byte ptr [r10 + 0xf0], 0
0x150000345  mov eax, dword ptr [rcx + 0x68]
0x15000034a  test eax, eax
0x150000350  lock dec dword ptr [rcx + 0x68]
0x150000354  mov byte ptr [r10 + 0xf0], 0
```

If the title advances past the gate under it, the decode is confirmed and the fix is to
make the platform dispatcher run — not to keep the invocation. If it does not advance,
the missing piece is not the gate and this section's chain needs revisiting.

**The experiment, run once (05:35, APK 20261202T042327Z).** Switch on, 60 s. It
finished about thirty seconds before the instruction to hold arrived, so it stands
as a run; nothing else was started on the device.

The three readings asked for:

1. **The gate line.** `DIAGNOSTIC the host cleared the gate count at 0x65e5c998a8
   (was 0x1)` — the count the title believed was 1, exactly as decoded.
2. **`[00]` did not re-park.** Twenty-one seconds in it faulted:
   `guest stopped on signal 11 at address 0x4 after 337106 calls (host thread
   24056)`, guest rip rva `0x1B15B26`, instruction `mov eax, dword ptr [rdi + 4]`
   with `rdi = 0` — a null walk inside a chain-scanning loop
   (`inc eax; dec eax; je; mov r8,[rdi+8]; … cmp dword [r8+rcx+0x150], 0x244`).
   The loader parked the thread to keep its frame, and the later thread tables show
   `[00] … no import in progress`, i.e. in no stub at all. A second fault followed
   two seconds later on host thread 24078.
3. **The frame path did not change.** 670 non-empty drains, fps 41.0–42.9, draws
   rising to 33 where the parked build sat at 1–2. **No content requests at all**:
   the server's counters (101,639 requests, 8.010 GB) did not move during the
   window, so the new string / `ReadFile` / `malloc` traffic the title began after
   the gate never reached the network.

**The prediction table, written after this run — stated plainly because the
ordering matters to anyone reading it later:**

| outcome | meaning |
|---|---|
| gate clears, `[00]` leaves the park | chain is exactly as decoded, progression runs on that thread, the fix is making the completion happen honestly — **this is what happened, followed by a fault** |
| gate clears, `[00]` re-parks on another handle | a second gate; the thread table names it |
| gate never clears | the arithmetic is not what the wait reads and the object at `+0x50` is not the gate's |

A fourth branch appeared that the table did not have: **the gate clears, the thread
leaves, and dies on a null dereference 21 s later.** So the gate was the blocker and
is now behind us; the next stop is rva `0x1B15B26`, downstream of it.

**Reading back from the fault (05:55, static).** The null `rdi` did not come from
an HLE return: it is loaded from a global, sixteen bytes into the landing pad of the
faulting function.

```
0x1b15abc  mov rdi, qword ptr [rip + 0x90b7775]   ; -> VA 0x14ABCD238 (rva 0xABCD238)
0x1b15abc  ... then: mov eax, [rdi + 4]           ; fault, address 0x4
```

That global sits in `.data` and is zero in the file image, so it is a bss pointer:
a table head that is null until something initialises it. Inside the faulting
module (`0x1b00000..0x1b60000`) there are **fourteen** references to it and **every
one is a load** — fourteen readers, no writer:

```
0x1b159aa 0x1b15abc 0x1b15bee 0x1b1674c 0x1b1686d 0x1b1695b 0x1b17558
0x1b1761a 0x1b176a9 0x1b17761 0x1b1786f 0x1b19202 0x1b1964c 0x1b376db
```

So the answer to "who was supposed to fill it, and did we answer that with a zero" is
**no, we did not answer it with a zero**: the head is the title's own static, read by
fourteen sites in its own module, and the code that would have filled it is what never
ran. That is the same shape as the gate, one level deeper: not a wrong answer from the
layer, but an initialisation that never happened on the title's side.

What the loop does with it, from the instruction after the fault:

```
mov r8, qword ptr [rdi + 8]
lea rdx, [rcx + 0xc0]
cmp dword ptr [r8 + rcx + 0x150], 0x244
```

a walk over a chain of records with a stride of `0xc0` looking for a tag of `0x244` —
a registry or table lookup. The tag's meaning in the title's data is not identified.

Two limits, stated rather than glossed: the whole-image scan for a *store* to
`0xABCD238` returned zero references, which contradicts the fourteen loads the module
scan found, so that scan is buggy and must be re-run before anyone concludes "nothing
writes it". And the faulting instruction's immediate is `[rdi+4]`, so the object it
wanted is not the head itself but an element reached through it.

**The writer, and whether the null is ours (06:10, static + one log check).** The
earlier asymmetry was my scan's fault, twice over: the first pass compared an rva-space
sum against a VA-space target and found nothing at all, the second used the wrong
instruction length for the REX form and found 554 false positives. The correct form is
`target_rva = tva + (index of the modrm byte) + 5 + disp`, and with it:

- **exactly one store** to rva `0xABCD238`, at rva **`0x21B8FA4`**, inside the
  container's own class;
- 553 loads, a number I do **not** trust: the module-window scan found 14 and one of the
  two is over-counting. The single store is the result that matters.

The writer is an allocation followed by an initialisation:

```
0x21b8f86  mov edx, 8
0x21b8f8b  call 0x4d9c160        ; allocate
0x21b8f90  mov rcx, rax
0x21b8f93  test rax, rax
0x21b8f96  je 0x21b8fa3          ; on failure: store NULL
0x21b8f98  mov rsi, rcx
0x21b8f9b  call 0x2743360        ; initialise the new object
0x21b8fa0  mov rcx, rsi
0x21b8fa3  mov qword ptr [rip + 0x8a1428e], rcx   ; the head
```

So the head is null in either of two ways: the function never ran, or it ran and its
allocation failed and it stored the null deliberately. **The run distinguishes them**:
`diag1.log` has 61 heap calls and **not one returned null**, so no allocation failure can
account for it. The likelier reading — and the one consistent with everything above — is
that this code never executed and the head stayed at its bss zero.

**Answer:** we did not answer it with a zero. The head is the title's own static, its
single writer is an init path that did not run in this run, and the fault is what that
looks like from the caller's side. The next question is which init path `0x21B8FA4`
belongs to and why it is skipped — a question for the next session, with the phone
charged.

## 13. The main thread's park, read from the object (2026-12-02, 04:16)

The stack could not name the caller of the futex await at rva `0x258DB70` (the
frame above it is a virtual-dispatch thunk, a stale word), so the site itself now
carries a code cave: `GDK_FUTEX_PROBE=1` replaces the entry's five prologue bytes
with a jump to a cave that copies the object out of `rcx`, counts the hit, runs
the original five bytes and returns into the function. `rcx` is the object because
`mov rbx, rcx` is the fifth instruction, after the pushes the jump replaces. The
guest cannot call the host from a cave and the parked thread never reaches an HLE
call again, so the watchdog thread prints the rows.

One hit in 50 s, at t+19 s:

```
object 0x65e448d9f0  [obj] 0x0  fn+0x50 0x1421b8f00 (rva 0x21b8f00)
state+0x68 0x...00000001  event+0x70 0x320
p+0x78 0x65e56450f0  delegate+0x80 0x65e448d450
[delegate] 0x146186300 (rva 0x6186300)
```

`event+0x70` is `0x320`, **the same handle the stall report saw**, and it is the
auto-reset event that `CreateEventW(NULL, FALSE, FALSE, NULL)` returns at
`0x1dece75`. The three observations agree, which is what makes this an
identification rather than a guess.

**What the object is.** It is embedded at `+0x5A0` in a 0x638-byte container:
`task+0x70` is `container+0x610`, exactly where that constructor stores the event,
and `delegate+0x80` points at the container itself. The container is built by the
factory at rva `0x5BF0B10` (`mov ecx, 0x638`, then `call 0x1DECCB0`), which is the
**only** call site of that constructor in the whole image. Inside it the gate's
state word at `container+0x608` is explicitly initialised to zero, `+0x590` holds
`0x100010`, and `+0x4A0` points at the member at `+0x588`. At the park the state
word is **1**: one operation outstanding on that object.

**What would release it.** The wait path, after the gate, calls
`delegate[+0x20]` = rva `0x21B9230` (which tail-jumps to `0x4DA7430`) with the
pointer from `+0x78`, then the callback at `+0x50`, then `delegate[+0x28]` = rva
`0x4DA2850`. Both used slots live in the `0x4DA2xxx`–`0x4DA7xxx` task/dispatch
region — the same region as `0x4DBDE22`, the most frequent `ReleaseSemaphore`
poster in the run (12,533). So the completion has to come from the title's own
task machinery, and the platform-side worker that would carry it is the one parked
behind four functions that never execute (section 12). The two halves describe one
gate, seen from its two ends.

**What is still unproved:** which code sets `+0x608` to 1 (the operation start),
and which decrements it on completion. The next session should scan for the store
of an immediate 1 into `+0x608` and for the paired release, then check whether the
starter sits on the `0x55Exxxx` platform axis that never runs.

## 12. The batch was never broken; the drain was (2026-12-02, 03:00)

**Section 11's diagnosis is retracted, and the two readings it was built on were
artefacts.** Both are checkable in the logs it came from, which is why they are
written down here rather than deleted:

- **"the loader's present count freezes at 3"** — no run froze. The batch builds
  present `108,840` (`menu11`), `36,180` (`menu12`), `53,700` (`menu13`) and
  `40,620` (`menu14`) times. `menu11` also shows `lists=5 ran=5 waiting=0` for
  eight hundred frames: the title simply had not offered a frame list yet.
- **"every flush prints `entries=0 lists=0 draws=0 targets=0`"** — it printed
  what the handoff held, and until roughly fifteen seconds in the handoff holds
  only the five two-command lists the title closes at startup. `menu12`, the one
  batch run that was left going long enough, printed `lists=1 draws=1`.

**What is true, and measurable in every run of both builds: the drain loop takes
one list per display frame.** `takes=1474` over `1416` frames is the proof, and it
holds whether the submit is batched or per list. The loop's exit condition is
`elapsed >= 12 ms`, so one list cost at least 12 ms, and it was not the fence and
not the GPU: the lists being taken were five-command barriers (`3221 commands
across 135 lists`). The cost was the loader's tables, copied **inside** the loop —
`resources()` and all `10,241` pipeline descriptions (~7 MB, ten thousand
separate allocations) were cloned once per list. A barrier and a frame list cost
the same, and `waiting` climbed to the 65,536-command cap because nothing else
could have been true.

### What changed

| change | why |
| --- | --- |
| tables snapshotted once per display frame, behind `bridge::TABLE_VERSION` | removes the ~12 ms per-list copy; a table that has not changed is not copied at all |
| one `Executor::begin` / N `run_into` / one `flush` per display frame | one command buffer, one submission, one fence, as section 11 intended |
| a frame that recorded nothing is never submitted | an idle frame costs no queue round trip |
| uploads cached per frame on the executor, not per list | a frame's lists share their vertex buffers |
| a target several lists filled is transitioned once | it stayed `COLOR_ATTACHMENT_OPTIMAL` for the whole frame, so the second transition had no legal `old_layout` |
| overlays cached per presented plane | the title double buffers, so `show()` rebuilt — and never destroyed — a pipeline and a descriptor pool **every frame** |
| `begin`/`flush` counters logged every 60th frame whether or not anything was recorded | a zero from a loop that never ran and a zero from an empty frame look identical otherwise |

### Measured, same phone, same title

```
before:  takes=1474 got=305  waiting=60546  fps=47.0   1 list per frame
after:   takes=8222 got=5471 waiting=0       fps=56.1  594 lists in one frame
         the frame's drain took=594 entries=594 lists=594 batched=594
                           draws=297 targets=2 why=budget ms=65.01
```

`waiting` reaches zero and stays there; the 594-list frame is one command buffer
carrying 594 of the title's lists and 297 draws, submitted once. The panel still
agrees with the readback: `dominant=#3df23d` and `screencap` reading
`(61, 242, 61)` at three points of a 3120x1440 capture, and a different run
shows a different colour, so the window is still tracking the title's live state.

The `4,151` lists that are offered but never run (`lists=10927 ran=5471`) were
dropped by the handoff's 65,536-command cap during the burst before the drain
caught up. That is the cap doing its job, not a defect.

### Where the title stops now

The host is no longer the constraint, and the next stop is the title's own:

- **The load ends on its own.** `6,680` range requests, `447 MB`, `6.5 MB/s`, every
  one a `200`, no failures and no retry loop — and then the title asks for nothing
  more for the rest of the run. One path is genuinely absent from the dump:
  `GetFileAttributesW("G:/./data/data/effects/animimgfilters.zmt") -> not found`.
- **It then spins.** `3,144` presents a second, `45,492` draw commands and
  `2,138,324` characters written per ten seconds, and no subsystem call at all:
  the steady state is `d3d12.Device slot 80` twice, the queue's timestamp
  frequency, `slot 81 frame paced`, present.
- **The worker pool is not stuck.** The 43-thread table shows the 16-thread pool
  at `0x14221C3C2` turning over (release counts in the thousands) while a handful
  of threads sit on semaphores released zero times.

Two explanations were tested and refuted, and both are worth not paying for twice:

1. **The `sputc` flood is not a loop.** The caller is rva `0x1b33330`–`0x1b3343c`
   inside `operator<<(std::ostream&, const char*)`: the `_Pad` loop writing
   `fill()` (space, `+0x58`) `width - length` times, then `call [rax+0x48]`
   (`xsputn`) for the body and `mov qword [rsi+rax+0x28], 0` to reset the width.
   All `100%` of the characters are `0x20`. The title logs a padded line per
   frame; that is formatting, not a spin. The body goes through the title's own
   streambuf vtable, which is why no text reaches this loader: `?sputc@` has no
   handler and answers zero.
2. **Completion ports are not the missing signal.** `GetQueuedCompletionStatus`,
   `CreateIoCompletionPort`, `PostQueuedCompletionStatus`, `BindIoCompletionCallback`
   and `ReadFileEx` appear **zero** times in the image, so nothing is waiting for
   an I/O completion packet.

The instruments for the next session are in the loader and are inert unless
switched on:

| switch | what it prints |
| --- | --- |
| `GDK_CALLCOUNT=<seconds>` | the calls of the interval, most frequent first, with the last value each produced, then the thread table |
| `GDK_TEXT=1` | the characters written through `MSVCP140!?sputc@`, the most frequent six, and the caller's rva |

### The present is the frame boundary (2026-12-02, 03:25)

The console does not submit through `ExecuteCommandLists` — that call appears
**zero** times in every run — so the present is the only frame boundary the title
gives us, and a handoff that waited for `Close` was executing the barriers and
nothing else. `OfferPresent` now hands over every list's delta since its last take
at each present, ordered by a per-command sequence stamp so the deltas run in the
order their recording began, with `Close` still offering for the lists that close.

```
before:  lists=10927   ran=5471     waiting=0
after:   lists=147875  ran=147859   waiting=192    refused=0   fps=41.4
         present 114600 hands over 1 deltas, 33 commands, 0 of them still open
```

Two defects sat behind it, and both were ours:

1. **The recorder's 65,536-command cap dropped work instead of handing it over.**
   A list that reached the cap kept resolving targets and kept getting closed, so
   it looked busy and offered nothing — which is indistinguishable from a title
   that never submits. It now hands the list's work over and starts the list
   again, so the cap bounds memory without discarding anything.
2. **`framebuffer` creation never inserted into the cache.** Every draw on a
   target created a `VkFramebuffer` that was never destroyed. At one list a frame
   that was invisible; at 157 it exhausted host memory
   (`framebuffering the title's target: A host memory allocation has failed`, 19
   lists refused per frame). It is cached per `(pipeline, target)` now.

**The picture changed, and the change is the point:** the frame is now the title's
own clear — `black=8294400 dominant=#000000`, `screencap` reading `(0,0,0)` — where
before it was this host's stand-in colour. The title's real frame work executes
end to end (157 lists, 20–25 draws, one submission, no refusals), and what it
produces through this executor is black because the draws that run cannot build
their pipelines: `parsing the DXIL container: the container did not parse (code
-4)`. That is §6/§8 — the stripped containers — and it is now the only thing
between the host and a pixel that belongs to the title.

The title's log body is the one witness nobody has read yet. It is written by the
title's own `xsputn` into its own streambuf, so it exists in the guest's memory
and not in any call this loader sees; the buffer object is `Arg(State, 0)` at the
`sputc` call (vtable `0x145f42d70`, put pointers still zero at `+0x08`–`+0x28`,
the derived class's fields from `+0x30`).

### What the spin is made of (2026-12-02, 03:40)

`GDK_RIPS=1` histograms where in the title each HLE call comes from — the caller
is the instruction after the call, so a loop that touches the host is sampled at
every iteration. Six seconds of steady state, most frequent first:

```
1491205  rva 0x1b33430  MSVCP140!?sputc@            (the padding loop of the log line)
  52013  rva 0x32113    d3d12.CommandList!#146      (barriergroups)
  52011  rva 0x433434    WaitForSingleObject         (a lock: WaitForSingleObject(h, INFINITE) == WAIT_OBJECT_0)
  41613  rva 0xa1c2d7    QueryPerformanceCounter
  41612  rva 0x4fa3262   memcpy
  41610  rva 0x2482b37   d3d12.CommandList!#72       (from the frame/present function)
  31208  rva 0x327cb     #34        31208  rva 0x33317  #50
  31208  rva 0x33396     #70        31208  rva 0xbff06  #12  (draw)
  31207  rva 0x327bc     #25        31207  rva 0x4e4cac9 #32
```

Three things follow, and the third is the one that matters:

1. The render loop is real work, not an idle spin: `5,201` draws a second, each
   preceded by its own state-setup sequence (pipeline, targets, root signature,
   topology, descriptor heap) from a tight cluster of call sites. Against `3,144`
   presents a second that is **1.7 draws per frame** — a nearly empty frame,
   recorded and presented as fast as the CPU can.
2. The lock is the title's own: `0x433420` is
   `WaitForSingleObject(rcx, INFINITE) == WAIT_OBJECT_0` and returns immediately,
   so `#146` costs one lock and one call, 8,669 times a second.
3. **The loop touches no subsystem of ours that could answer "not yet".** Every
   call in it is a D3D12 recording slot this loader answers with success, the
   query performance counter, a memcpy, or the title's own lock. There is no stub
   in the loop for the state machine to be waiting on — so the spin is not a poll
   of a value we return, and the branch that keeps the title here reads its own
   state.

That makes the next question narrow and different from the one this section
started with: the frame thread is not the thread that would advance the title, and
about twenty threads sit on semaphores and events released zero times (the
`PrintThreadActivity` table names each handle and the `CreateEventW` /
`CreateSemaphore` call site that made it). Which of them should have been woken,
and by what, is the gate.

### The main thread is blocked (2026-12-02, 03:50)

The thread table now answers four things per thread: the handle, the wait's
timeout, the waiting call site's rva, and the `CreateEventW`/`CreateSemaphore`
call site that made the handle. Slot `[00]` is the first thread to make an HLE
call, so it is the main thread, and it is **not** the thread that spins:

```
[00] WaitForSingleObject(0x320) from rva 0x258dba6, INFINITE, released 0 times,
     made by CreateEventW from rva 0x1dece7a
[01] WaitForSingleObject(0x1d0) from rva 0x55e8b2a, INFINITE, released 0 times,
     made by CreateSemaphore from rva 0x55e8880
[03..16] WaitForSingleObject(...) from rva 0x221c3c2, INFINITE, released 2..2463 times,
     made by CreateEventW from rva 0x1ad0e0f
```

What the disassembly says about each:

- **`[00]`, the main thread**, is in a futex-style await at rva `0x258db70`:
  `lock xadd [rbx+0x68], 0x80000000`, and when the state word was already zero it
  skips the wait — otherwise it waits on the event at `[rbx+0x70]` and then clears
  the state word. The event came from `CreateEventW(NULL, FALSE, FALSE, NULL)`
  through the thunk at rva `0x19ecd00`, stored by a constructor at `0x1dece52`.
  It is auto-reset, initially unsignalled, and **nothing has ever signalled it**.
- **`[01]`** is a worker loop: `WaitForSingleObject(semaphore, INFINITE)`, then
  dispatch work from the object (`[rbx+0x118]`), then loop. The semaphore is
  `CreateSemaphore(NULL, 0, 1, NULL)` from rva `0x55e8880` — the same region as
  `InitializeApiImplEx2` (`0x55E2CC5`), so it is the title's platform layer. It is
  waiting for a work item that nothing posts.
- **`[03]`–`[16]`** are the 16-thread job pool, and it is alive: releases in the
  hundreds, up to 2,463.

Neither of the two suspicions holds as stated. **Every handle is created by title
code** — the creating import (`CreateEventW`, `CreateSemaphore`) is one this loader
answers, but every call site is inside the image, so there is no "subsystem we
implement" holding a handle it owes a signal on. And **no wait is on an I/O
completion event**: every creator site is a constructor or a pool, not the read
path, and the reads themselves still complete inline.

What is left is the sharper version of the same question: `[01]`'s semaphore is
posted by whatever queues work into the platform layer, and `[00]`'s event is
signalled by whatever completes the object at `[rbx]`. Both are title code, and the
next step is to find who should call `SetEvent`/`ReleaseSemaphore` on those two
handles — which means finding the object, not the thread.

### Every place that could release a wait (2026-12-02, 04:00)

`SetEvent` and `ReleaseSemaphore` are the only two ways a guest wait ends, so the
functions that call them are the complete set of functions in this image that
could wake the parked threads. Enumerated from the image itself — the IAT slot for
each, every `call [rip+disp]` to it in `.text`, and the containing function from
`.pdata` (299,257 functions):

```
ReleaseSemaphore  (5 sites)
  function 0x55e8b00: call at 0x55e8bdd      function 0x55e8d70: call at 0x55e904f
  function 0x55e915f: call at 0x55e9349      function 0x55e93f0: call at 0x55e945d
  a thunk at 0x7334
SetEvent          (5 sites)
  function 0x43ae840: call at 0x43ae859      function 0x55dd488: call at 0x55dd4b1
  function 0x56001a0: call at 0x560026d      thunks at 0x5931 and 0x22188a7
```

**All four `ReleaseSemaphore` functions are in the platform region
`0x55e8`–`0x55e9`** — the same region that creates `[01]`'s semaphore
(`0x55e8880`) and waits on it (`0x55e8b2a`, inside the function at `0x55e8b00`).
So the platform layer is both the waiter and the only thing that could post it.

The runtime side, one eight-second interval:

```
       9684  from rva 0x4da42b6  SetEvent
       9035  from rva 0x6380     ReleaseSemaphore
          2  from rva 0x9d8ed9  SetEvent
          1  from rva 0x41d8777 ReleaseSemaphore
          1  from rva 0x247fd19 SetEvent
          1  from rva 0x537f85e SetEvent
```

Two things are worth reading off that. The signalling machinery works — nine
thousand of each a second — so the platform worker is not parked because this
loader mishandles a signal. And **neither hot caller is one of the ten sites
above**: `0x6380` is the return into a small atomic-increment-then-release helper
at `0x6340` (`lock cmpxchg`, then `call` the import), and `0x4da42b6` is the same
shape for `SetEvent`. The title funnels both signals through helpers, so the caller
this loader records is the helper and the subsystem above it is one frame further
up the stack.

That is where the next instrument goes, and it is small: record `[rsp]` **and** the
helper's own caller return address at a signalling import, which is one more word
up the stack, and the ten sites above become attributable at runtime. Until then
the honest statement is the static one: the platform layer's four release sites are
the only candidates for `[01]`, and its semaphore has been released zero times.

### The signalling sites, attributed (2026-12-02, 04:05)

The helper a signal goes through hides its caller, so the loader now records the
return address **and** the first stack word above it that lands in the image. One
interval of `ReleaseSemaphore`, keyed by that pair:

```
 12533  caller rva 0x6380  above rva 0x4dbde22
  2668  caller rva 0x6380  above rva 0x4e8a9fd
   889  caller rva 0x6380  above rva 0x24825d2     (the present function)
   649  caller rva 0x6380  above rva 0x56a0d       (the generic park helper)
    63  caller rva 0x6380  above rva 0x248268f     (the present function)
    25  caller rva 0x6380  above rva 0x5c37b
     3  caller rva 0x6380  above rva 0x4a4a
```

**Not one of them is `0x55e8b00`, `0x55e8d70`, `0x55e915f` or `0x55e93f0`.** Those
four functions are the only code in the image that could post `[01]`'s semaphore,
and they **never execute**. That is the answer to the question this section asked:
the platform layer's worker is parked on a semaphore whose only possible posters
are on a path the title has not taken.

Two things follow. The frame path does signal — `0x24825d2` and `0x248268f` are
inside the present function — so `ReleaseSemaphore` is not broken and the frame
thread is not starved. And the four platform functions being dead means the title
never entered the part of its platform layer that dispatches work to `[01]`, which
is consistent with a main thread that parked before asking it to.

**The main thread's own attribution did not succeed**, and the failure is worth
recording rather than hiding: its park is `caller rva 0x258dba6` with a "frame
above" of `0x3d2910`, but `0x3d2910` disassembles to a virtual-dispatch thunk
(`mov rax,[rcx]; mov ecx,edx; mov rdx,r8; mov r8d,r9d; jmp rax`), so the value is
a stale stack word and not the caller. The futex needs a different method: sample
`rbx` at the park (the object) rather than guessing up the stack, which means
either a probe at `0x258db70` or finding the object by its event handle in
writable memory. Neither is done.

## 11. The handoff had no frame boundary (2026-12-02, 02:10)

**Its second half is retracted by section 12.** The handoff fix below stands and
is what made the title's frames reach the host at all; the claim that the batch
was broken, and the `presents=3` freeze it was built on, do not.

Asking for a main menu turned up a defect that sat in front of everything else,
and it was not the title's: **the host executed eight lists where the loader
offered ten thousand.**

Instrumented on both sides, the numbers were contradictory until the shape of the
offers was looked at: the loader logged `offer 10500: 5 commands, 18763 kept` —
every offer a **five-command list**, two hundred a second — while the host's takes
came back empty and the pending buffer climbed to the 65,536-command cap. The
handoff flattened every closed list into one stream, and the host drained it in
16,384-command chunks. A real GPU executes command lists in submission order and
takes a present as the end of a frame; ours had no frame, only a byte pipe, so the
display showed whatever had accumulated — thirty seconds of recording executed as
if it were one frame.

The fix is in the loader's handoff: it now keeps a **queue of lists**, each with its
own length, drops the oldest when over the cap rather than refusing the newest, and
the host takes **one list per call**, in order. `run_title` drains that queue within
a budget (256 lists or 12 ms) instead of taking a single list per frame.

Result, same run: `takes=1487 got=373` (was `takes=1745 got=8`), the target shows a
different state's stand-in colour each run (`dominant=#f23d3d`, then `#f2e63d`), and
`screencap` reads that same colour off the panel — so the window and the readback
agree again. Still outstanding, in order:

1. **The host is still behind**: `waiting=58770` at the cap. Each list costs a
   submit and a fence wait in `Executor::run`, so ~12 lists execute per second where
   the title closes 300. `Executor::begin` / `run_into` / `flush` exist for
   the batch (one command buffer per display frame, one submission), and the
   renderer is back on the per-list path because the batch has failed twice. The
   counters now say where: with the batch enabled, **every** flush in a run
   prints `entries=0 lists=0 draws=0 targets=0` (400 of them, not just the first
   eight), and the loader's present count freezes at 3 while the title keeps
   calling into it — so the display loop stops before the title's first list
   arrives, and `run_into` is never entered at all. The next attempt starts by
   finding what in `begin`/`flush` stops the loop, not by changing the batch's
   shape: the counters rule out "the loop ran on empty lists".
2. **The window shows black** while the target holds colour: `show(view)` only
   fires when the presented view *changes*, and with many lists per frame the plane
   that reaches the screen is not the one last filled.
3. Then, and only then, what the title actually draws once its frames execute.

## Start here (2026-12-02 01:50, after the long session)

**Read section 12 first.** It supersedes this section's last open item: the
batched submit is finished and measured, and the host is no longer what holds
the title back. The seven corrections below still stand unchanged.

**Where it stands.** The title's recorded D3D12 frame runs on the phone's Vulkan
device and its pixels reach the panel — proved with a program this host assembles
itself, because the title's own programs cannot be compiled (they carry no code).
The chain — heap, resources, recorded command stream, pipeline-state stream and its
walk, pipeline object, bind, draw, write, readback, present — is measured and
working. What is missing is the title's *shading*, and that is a content problem,
not a rendering one.

**The corrections, in the order they happened. Each one replaced a claim this
file used to make; the old sentences are marked "corrected" where they still
appear below.**

1. **`operator<<` was not the present** (2026-11-30). The present is
   `CommandQueue` slot 32 with slot 35 behind it, not a name dispatch.
2. **The executor issued no draws at all** (2026-12-01 23:40). The figure
   "615–723 draws per list" was the *recorded* slot count
   (`the title's list, by kind of command`), never the executor's. `report.draws`
   was 0 on every list: the pipeline was refused, so the draw was. Section 5
   states this in full.
3. **The stream walk's size table was wrong** (2026-12-01 23:45). `blend` is
   0x148, not 0x108; `depth stencil 1` is 0x38, not 0x40. With those corrected
   the 688-byte stream walks exactly to its own length. Section 6.
4. **The title's shader containers are stripped of their code** (2026-12-01
   23:55). Well-formed `DXBC`, `DXIL` chunk ends in `NOBC`, no bitcode magic
   anywhere. Section 6.
5. **The frame binds two kinds of state** (2026-12-02 00:20). 341 of 1023 draws
   bind image-resident stripped containers (substitutable); 682 bind a heap state
   whose "programs" are runtime identifiers, not code, and never will be
   substitutable. Section 8.
6. **The first non-black frame** (2026-12-02 01:40). The stand-in path draws, and
   the panel shows its colour. Section 9.
7. **The console-ISA track was scoped and stopped** (2026-12-02 01:45). 5,575
   programs in `shaders.rpf`; no plaintext code in the archive; entry table not
   readable by probing. Section 10.

**What is still open.** The title's own picture needs either the console shaders
translated (a separate project, needing an RPF9 reference implementation first) or
a richer substitute than the flat-colour stand-in. The rendering side has no known
defect left.

## Current finding

**The title runs its frame loop inside the Android app and presents through this
host's surface. The present is `CommandQueue` slot 32 (`0x24824C1`) with slot 35
(`0x2482689`) behind it, not a name dispatch — that earlier reading is retracted
below.**

Measured, in the app on the phone (`R3GYB059FHF`), 2026-11-30 23:58 local:

- `bridge: the title presented; this host draws the frame presents=121440
  width=3840 height=2160` — 121,440 presents over roughly two minutes, still
  running when the capture was taken (2026-12-01 00:08 local). Earlier runs
  stopped at `signal 11` after 819,272–920,780 calls; a fault now parks the
  loader's thread under the bridge instead of exiting, so the host keeps the last
  frame and the app stays up.
- The screen is the host's clear, not the title's picture: the D3D12 layer is a
  null device, so the title's command lists are recorded and never executed, and
  the presented plane carries no title pixels. The display is driven, the pixels
  are ours.

What had to be true for that to happen, in the order it was found:

1. **The initialisation can be honest.** `InitializeApiImplEx2` → `E_NOTIMPL`
   stopped the title at the error helper's `int3` (`0x145A91C21`) after 36,733
   calls. Returning `S_OK` with a real `xgameruntime.ApiState` object behind it —
   no `GDK_XBL_LIE` — lets the title take its own accept path
   (`0x55E2D43 mov byte [146E04E88h],1`) and continue. Nothing else was needed:
   the title writes its ready bytes itself.
2. **The CRT layer must answer the stream constructors.** With the initialisation
   honest, the run died at 737,526 calls inside a temporary `ostringstream`:
   `_Mystrbuf` held a stale return address (`0x1441F6C20`) because this HLE had no
   answer for `??0?$basic_ios@…`, `??0?$basic_iostream@…` or
   `??0?$basic_streambuf@…`. Implementing them with MSVC's own field offsets
   (`_Mystate +0x10`, flags `+0x18`, precision `+0x20`, width `+0x28`,
   `_Mystrbuf +0x48`, tie `+0x50`, fill `+0x58`, and the virtual base's offset
   read from the object's own vbtable) took the run to 803,456 calls and named the
   present path.
3. **Both presents must be answered.** `CommandQueue` slot 32 returns `E_NOTIMPL`
   and the title takes `mov ecx,eax; call 0x144E9B660` into its error report,
   which ends at `int3`. Slots 32 and 35 both mark a frame boundary, so both hand
   the moment and the window's size to `VictoryLoaderPresent`.
4. **The app path.** The APK links `libvictoryloader.so` and calls
   `victory_loader_start(game, argc, argv, host)` with a present callback. The
   rebuilt APK carries tonight's loader; the title sits in the app's files
   directory (`files/title/` plus the title's executable, 120 MB) and the 209 GB of
   archives stream from the PC over `adb reverse` (`files:7002`, HTTP ranges),
   configured through `files/arguments.txt`. `io.japp.blackscreen` holds a
   full-screen overlay when it runs; it has to be stopped before the app's frame
   is visible.

### The retraction

The previous "Current finding" said the per-frame path was a name dispatch — the
function `0x1455EA1B0` formatting `"XblInitialize"` and handing it to an
interface at `object+0xD0` that the title never binds. **`rva 0x1B332B0` is
`std::operator<<(std::basic_ostream<char>&, const char*)`**, not a dispatcher:
131 `call rel32` sites, no vftable entry, the `rdx` pointer only `strlen`ed and
forwarded. `[rsi+rax+28h]` is `_Mwidth`, `+0x48` is `_Mystrbuf`, and the two
"interface slots" are `_Lock` and `xsputn`. The `"XblInitialize"` string is the
text of a libHttpClient trace record at level 5, published only if a trace
listener exists. `docs/xgameruntime-scope.md` §2 carries the same retraction with
the instruction-level evidence.

### What the frame loop actually does

Measured in the app, one run, 38,760 presents: the per-frame sequence is
`CommandQueue` slot 16 (from `0x2482608`, with a pointer and a frame counter),
device slot 80, timestamp frequency, allocator slot 8, device slot 80 again, then
the two presents. **Zero command lists are ever executed**, and the title reads
**zero bytes of content** — the file server behind `adb reverse` logged no
request at all across 78,660 presents, so the loading phase is not bandwidth
bound and has not started.

The recorder is not idle, though, and an earlier reading of this file said it
was: with a per-slot histogram every 3,000 commands, the frame loop records
thousands of calls, and the slots are the standard graphics ones — `146` and
`139` (console extensions), `72`, `74`, `70`, `50`, `52` (draw variants), `32`,
`34`, `36`, `25`, `20`, `12` (render-target and view state, root descriptors,
bundles, dispatch, scissors). So there is a command stream to execute, and what
is missing is the submit: `ExecuteCommandLists` is never reached, which is why no
recorded work has ever run.

Slot 16 was answered `E_NOTIMPL`. Answering it as *the work submitted before has
completed* — true by construction here, because this device never submits
anything to a GPU — makes the title start recording: the next run shows
command-list slots 131, 132, 139 and 32 going into the recorder. Those are the
console's copy/upload commands, one of them carrying a megabyte at a time, which
is the title filling buffers. Still no `ClearRenderTargetView`, no
`ExecuteCommandLists`, no draw: **the title is in its content-loading phase, not
its draw phase**, and that is the gate between the host's colour and the title's
picture.

Two consequences for the next step:

- The execution layer's first useful target is the upload path (slots 131/132/
  139), not the draw path: until the title's loading finishes it records no
  draw to execute. Resources already have real guest memory behind them
  (`CreateCommittedResource` → `D3DAllocate`, recorded in `d3d.Resources`), so
  there is somewhere for a copy to land once the arguments are decoded.
- The clear-colour channel is built end to end and idle: the loader reads the
  four floats of `ClearRenderTargetView` at command-list slot 46 and hands them
  over the bridge (`VictoryLoaderClear`), and the host paints that colour instead
  of its stand-in the moment one arrives. It has had nothing to paint, because
  the title has not cleared anything yet.

### What the loading phase has actually moved

Measured with byte accounting in the server behind `adb reverse`, after killing
the duplicate servers that had been sharing the port (Windows `SO_REUSEADDR` let
three of them bind `7137`, so an earlier "0 requests" reading was an artefact of
whichever one accepted):

- The title opens `G:/appdata0.rpf`, `common.rpf`, `movies.rpf`, `shaders.rpf`
  during startup; the loader is in remote-stream mode
  (`loader: content -- remote stream -- local (none), remote 127.0.0.1:7002`).
- It then reads **4,099 bytes** — four requests, all of `appdata0.rpf`, all in
  the first 6.8 seconds — and asks for nothing else for the rest of the run,
  across tens of thousands of presents.

So the first clear is **not** gated by content volume and not by bandwidth: the
phase stalls after 4 KB. Ten worker threads sit in `WaitForSingleObject` in the
same pool function (`0x14221C3C2`), which is an idle pool rather than a blocked
read, and the frame thread keeps presenting. Where the load goes quiet is the
open question.

### Where it stops now

`signal 11` after 819,272 / 897,135 / 920,780 / 941,152 / 1,080,775 calls, ten
seconds to two minutes into the frame loop, so it is not a fixed instruction
count. One run was decoded: `0x6301356a15`, guest `rva 0x4FC21F5`, `rdx` null,
the fault address equal to `rcx`, inside title code reached from `0x141B4B4CB` in
the function at `0x141B4B3D0`, the block before it `rva 0x585F3F0`. The other
stops were not decoded, so "same site" is true of exactly one of them. Not yet
diagnosed.

Also fixed tonight, because it ended the frame loop sooner: `d3d12.Resource` slot
8 copied the title's `0x6C8`-byte layout record out of a pointer that sometimes
lands at a page boundary, and the copy faulted the run at 294,188 calls. The copy
is now behind a page-residency check and reports the pointer it refused.


## Two open questions (2026-12-01, 06:30)

The frame runs, and the picture is black. Two specific questions stand between
here and a pixel, in the order they have to be answered. Each names the evidence
that settles it, so a fresh session starts from the question and not from a theory.

### The frame runs on the phone's Vulkan device (2026-12-01, 03:00-06:00)

Measured: **60 to 291 of the title's own draws per frame**, each with its recorded
pipeline state, render target and descriptor heap, at **58 fps**. The live status
line read `presenting frames=43610 fps=58.0 extent=3120x1440 lists=10935 ran=105
waiting=0`. The screen is black: one colour across an 80x80 sample of a 3120x1440
screencap at 06:12 (`renders/XBOX-3/screen-0612.png` in the Captain's drive).

The stops it took to get there, each one ours:

1. **The dump decoder faulted on the frame list.** `GDK_LISTDECODE=1` read
   `OMSetRenderTargets`' count from `args[0]` - the command list pointer - walked
   4096 garbage entries and took a `signal 11` inside the loader, which ended the
   recording thread at ~296 k calls. With decode off the same build reaches the
   frame loop.
2. **The import trace never switched off.** `static const bool traced = ... ||
   (CallsLogged < 2500)` initialises once, on the first call, so it traced every
   call for the whole run: 2.5 GB of logcat in five minutes.
3. **The host dereferenced guest memory directly.** A bad pointer faults into the
   loader's `SIGSEGV` handler, which reads it as a guest fault and retries, so the
   render thread stopped with no message and no crash. Every read now goes through
   `victory_loader_read_guest`.
4. **The argument convention was off by one.** The record keeps the method's `this`
   in `Args[0]`: the clear's handle is `Args[1]`, its colour the float4 at
   `Args[2]`, a descriptor's resource at `+8`.
5. **One frame is several lists.** The handoff accumulates what each list recorded
   between takes instead of replacing it, and the executor keeps the target a
   previous take bound: 26 fps became 58.
6. **The depth test was why no draw ran at all.** A state that enables it cannot be
   built for a pass with no depth attachment, so Vulkan refused the pipeline and
   the executor issued nothing. It turns the test off, names the state that asked
   for it, and draws.

### 1. Why do the closes stop?

**The observation.** The host's status line read `lists=10935 ran=105 waiting=0` and
then stopped moving: 10,935 offers, 105 taken, nothing waiting. The title kept
presenting - 43,610 frames by 06:12 - but no new command was offered after roughly
twenty minutes in. `waiting=0` is the important half: the handoff is *empty* on
every frame, not backed up, so the title is presenting from a list whose recorded
vector is not growing.

**The evidence that settles it.** `loader.cpp` now carries the counters and they
only need a build: `GCloses` counts every `Close` in the process, and the present
hook prints, for the first present and every six-hundredth after it, `count`,
`planes`, the first plane field, whether that list is known, the target it last
recorded, and `GCloses`. One run answers it:

- `GCloses` still climbing while offers stop -> the closes happen but the delta is
  empty (the list was emptied, or `Reset` cleared it and the cursor was not
  rewound).
- `GCloses` frozen -> the title stopped closing, and the next question is which
  thread stopped and where; the stall report (`no HLE call for ... ms`, the
  per-thread table, the register dump) is the tool, and it is the same
  investigation as the `0x585F3F0` stall recorded above.

### 2. Why is the present hook's condition never true?

**The observation.** With the hook installed, `presented plane is what` appears
zero times in a live capture, and `its plane is` never appears either. A hook that
silently never fires is the class of defect that has cost this project three
separate nights.

**Settled on 2026-12-01 at 17:48 - the hook fires, and the plane changes shape
within half a second.** This section used to end in three candidate branches. All
three are now measured, and none of them is the defect the section assumed:

```
17:48:37 present 1 sees count 1 planes 0x1475e7300 first 0x71f37e2000, list known, its target 0x0, 585 closes, 0 targets set
17:48:37 present 2 plane 0 at 0x71f38f1750: 71f37af000 0 0 0 0 0 0 0
17:48:37 the presented frame is list 0x71f37af000, its plane is 0x71d6480000
17:48:37 the presented plane is what the window shows resource=0x71d6480000 draws=0 clears=1
17:48:38 present 600 sees count 1 planes 0x71f38f16c0 first 0x65e8d3d000, list missing, its target 0x0, 1024 closes, 801 targets set
17:48:38 present 3 plane 0 at 0x71f38f16c0: 65e8d3d000 1 1475e0de0 71f38f16a0 71f38f1670 0 0 0
```

`count` and `planes` are never zero, so the present does arrive through
`d3d12.CommandQueue` slots 32/35. The list is `known` for the first presents, the
hook publishes the target, and the window shows it: **the hook was never broken -
it had never been given a list with a target before that build.** `LastTarget` is
zero only on the very first present, which is honest (`0 targets set`).

Then the plane's first qword becomes `0x65e8d3d000`, which is what
`d3d12.Device slot 80` hands out - the display/pacing object - and every present
after that reads `list missing`. There are two present shapes, and the title
switches to the second one within half a second of presenting. The old belief
that the hook never fired came from a line that printed on present 1 and every
600th after, while the shape it was looking for existed for about 500 presents.

**The evidence that would have settled it, if it had ever run.** The same patch
logs the condition on every watched present: `count` (from
`Arg(State, 1) & 0xFFFF`), `planes` (from `Arg(State, 2)`), the first qword at
`planes` (the presented list), whether that list is in `d3d.Lists`, and
`LastTarget`. The three answers are distinct:

- `count` or `planes` zero -> the present arrives through a slot this handler does
  not cover (`case 32`/`case 35`); find the slot from its caller.
- the list is `missing` -> the presented handle is not the recorder's object (a
  wrapper, as with `SetPipelineState`), and the loader has to map it.
- `LastTarget` zero -> no `OMSetRenderTargets`/`ClearRenderTargetView` reached the
  recorder for that list, so the draws belong to other lists and the presented
  plane is written somewhere the host never sees.

### The static check, before the run (2026-12-01)

Read against the recorder rather than against a log, the hook's three conditions
are not equally likely to be dead, and only one of them can be:

- **`count` and `planes` are live arguments.** They are `Arg(State, 1)` and
  `Arg(State, 2)` - `rdx` and `r8` as the stub parked them - so there is no
  recorded field behind them for the recorder to leave unfilled. The one way they
  come out wrong is arriving on an object or slot this handler does not cover.
- **The list lookup is keyed the same way the recorder keys it.** `d3d.Lists` is
  filled with `d3d.Lists[self]` and `self` is `Arg(State, 0)`, the title's own
  interface pointer, so a present whose plane carries that pointer matches.
- **`LastTarget` has exactly one writer**, the command-list recorder at slots 50
  and 52: it takes the clear's handle (`Args[1]`) or the bind's first handle
  (`Args[2]` read as a pointer), then the 32-byte view record, and takes
  `Resource` at `+8`. That layout is the loader's own -
  `D3DDescriptor { Kind@0, Format@4, Resource@8, Extra@16, Dimension@24 }`,
  `static_assert(sizeof == 32)` - written by `D3DWriteView`, so this field is
  filled by the loader itself and cannot be stale from another writer.

So the branch that can be false *by construction* is the third: a presented list
whose delta carries neither a clear nor a render-target bind never gets a target.
`GLastTargets` now counts every resolution in the process and the present line
prints it, which separates "this list has none" from "nothing ever had one" in a
single line.

Two things the same reading turned up, and both are fixed rather than left for
the run:

- **Guest reads in the present path were raw dereferences.** The plane array, the
  published handle, the clear's handle-and-descriptor in the recorder, and
  `ExecuteCommandLists`' list array all read guest memory with `memcpy`. That is
  cause 3 in the list above - a bad pointer faults into the loader's own handler,
  which retries the instruction and stops the render thread with no message - and
  a present is the worst place to find it. They go through `GuestRead` now, which
  is `process_vm_readv` and fails quietly.
- **Nothing said whether a target was ever resolved at all.** Two counters and a
  six-line sample of slots 50/52 now answer it; both are capped, so a long run
  cannot fill the disk with them.

## One run, mechanically (2026-12-01, pre-flight)

The APK staged now carries the instrumented loader, so nothing has to be built
before the run: `lib/arm64-v8a/libvictoryloader.so` inside `app-debug.apk`
(11,487,615 bytes) is 4,567,312 bytes, byte-identical to the staged build
(sha256 `71ab348f4986ac9547d140bc2c9b10f02f9a2cf0eaa334646b7da52c84393303`), and
holds the strings `its plane is 0x%llx`, `slot %u names handle` and
`targets set`. Confirm it in one line, from the repo root:

```
unzip -p android/app/build/outputs/apk/debug/app-debug.apk lib/arm64-v8a/libvictoryloader.so | sha256sum
```

Two things about that build are worth knowing, because both were silent. The
library in the APK is the stripped one: `llvm-strip.exe` is a Windows binary and
did nothing at all when handed the MSYS `/c/...` path - the build script's
`|| true` swallowed the error - so every APK before this one embedded the 40 MB
unstripped library. And the first repackage wrote the new 4.5 MB library over the
old APK without truncating, which left a valid but 47 MB archive with 36 MB of
dead bytes in it; deleting the APK and rebuilding gave the 11.4 MB file above.
The lesson in one line: check the size inside the archive, not the size on disk.

Then, with the phone attached:

```
ADB="<platform-tools>/adb.exe"
APK="android/app/build/outputs/apk/debug/app-debug.apk"

# The title's data folder is served from the host over the reverse tunnel. This
# is not optional and it fails quietly: without it the title reads
# `GetFileAttributesW("G:/appdata0.rpf") -> not found`, faults at address 0x0
# after 40,208 HLE calls, and nothing in the log says the service is missing.
(cd <work> && python content-server.py > I:/tmp/content-server.out 2>&1 &)
"$ADB" reverse tcp:7002 tcp:7137
"$ADB" reverse --list

"$ADB" install -r "$APK"

# Switches: an empty file, so nothing stale from an earlier run can turn the
# dump decoder on (it faults on a malformed count). Written on I:, never C:.
printf '# no switches: the counters are always on\n' > I:/tmp/loader.env
"$ADB" push I:/tmp/loader.env /data/local/tmp/loader.env
# The outer quotes are load-bearing: without them adb hands the redirect to the
# device shell, which runs it in / and reports "can't create ... No such file or
# directory" while the app's own files/ is untouched.
"$ADB" shell "run-as com.victory.android sh -c 'cat /data/local/tmp/loader.env > files/victory/loader.env'"

"$ADB" shell am force-stop com.victory.android
"$ADB" logcat -c
# The launcher activity is the framework's own NativeActivity, not a named
# subclass - there is no Java in this APK at all.
"$ADB" shell am start -n com.victory.android/android.app.NativeActivity
"$ADB" logcat -v time > I:/tmp/run.log
```

Leave the capture running for half a minute of frames, then read it in a second
shell:

```
"$ADB" exec-out screencap -p > I:/tmp/screen.png
grep -E "a loader switch is set|hle: close [0-9]+:|hle: list 0x[0-9a-f]+ slot 5[02]|hle: present .* sees count|hle: the presented frame|panicked" I:/tmp/run.log | head -40
grep "presenting frames" I:/tmp/run.log | tail -1
```

What each line settles, in the order the questions have to be answered:

| line | what it means |
| --- | --- |
| `hle: list 0x… slot 52 names handle 0x…: kind 4, resource 0x…` | the recorder resolved a clear's render target, so `LastTarget` is being filled. `resource 0x0` or `unreadable` means the descriptor is not where the recorder thinks it is and no list can ever carry a target |
| that line never appears at all | no clear and no render-target bind was recorded: the title clears or binds through a method the recorder does not name, and the present hook's third condition cannot be true |
| `hle: present N sees count … planes 0x…` | the console present reaches `d3d12.CommandQueue` slots 32/35. If it never prints, the present arrives somewhere else - look for `hle: present N (interval M)`, which is the DXGI swapchain path - and the hook is in the wrong place |
| `… list missing` | the plane's first qword is not one of the recorder's command-list objects, so the present names a wrapper (as `SetPipelineState` did) and the loader has to map it |
| `… its target 0x0`, `N targets set` above zero | some list holds a target and the presented one does not: the draws belong to other lists, which is the shipped-signal question, not a bug in the hook |
| `… its target 0x0`, `targets set 0` | nothing ever resolved a target anywhere: the defect is in the recorder and the present hook is not at fault |
| `hle: the presented frame is list 0x…, its plane is 0x…` | the hook fired and the host is now showing the resource the present named |
| `hle: close …` count | whether the title is still closing lists. A count that stops climbing while presents continue is the empty-delta question from above, now with `GCloses` to confirm it |

One thing to keep in mind while reading: `presenting frames=N fps=…` is the
host's own swap chain presenting, not the title's present, so that line says the
host is alive and nothing about the title's frame.

## The run of 2026-12-01 17:48, and what it settled

One install, one launch, seventy-four seconds of frames, captured to
`I:/tmp/run2.log` with `adb logcat -v time -s victory:V libc:F DEBUG:V
AndroidRuntime:E`. Both open questions have measured answers now, and the answer
to each is a line rather than a theory.

### The closes do not stop. The deltas are empty.

```
17:48:41 presenting frames=1186 fps=59.2 extent=3120x1440 queue=0 lists=10945 ran=73 waiting=0
17:50:01 presenting frames=5978 fps=59.7 extent=3120x1440 queue=0 lists=10945 ran=73 waiting=0
17:50:02 present 534600 sees count 1 planes 0x71f38f16c0 first 0x65e8d3d000, list missing, its target 0x0, 357025 closes, 712801 targets set
```

`lists=10945` and `ran=73` are frozen for the whole run while `GCloses` climbs to
357,025 (about 800 a second, thirteen per frame) and `targets set` climbs to
712,801. The loader's own accounting says the same thing without a counter:
`loader: lists that grew: 4, of those closed: 4, lists closed: 625, lists seen:
625` - the same 625 lists are closed hundreds of times each, and only four of them
ever held more than a handful of commands.

**Which lists hold the frame, without a dump.** The recorder already names them
when they cross a mark, and the answer is four objects:

```
17:48:38 list 0x71f37af000 is holding 128 commands and has not closed
17:48:38 list 0x71f37ad000 is holding 8192 commands and has not closed
17:48:38 list 0x71f37ae000 is holding 8192 commands and has not closed
17:48:38 list 0x71f375f000 is holding 8192 commands and has not closed
```

Four lists take the frame's recording and never close, and the list the present
names - `0x71f37af000` - is one of them.

**The device extension interface is a dead end, measured.** `d3d12.Device` slot 86
(and 55 and 67) hand out `d3d12.Device.iface.f3305a76` 42,420 times in one run,
and the title **never calls a single method on it** - a twelve-line probe on every
call of every `d3d12.Device.iface.*` kind printed nothing. It is an object the
title takes and puts down. Slot 61, the other candidate, is not a pipeline create
either: its first argument holds small integers (`0x100000000`, `0x200000001`, `2`,
`0x100000001`) and its second a rising counter, which is a label or fence shape,
not a `{size, pointer}` stream description. So this is the title's own pattern, not a
defect on this side: it re-records into the same four lists every frame, closes
them rarely and clears only some of them, while the lists it does close every
frame carry nothing new. That is why `lists` and `ran` freeze at 10,945 and 73
without any offer being lost - there is nothing to offer.

So the first branch is the true one: **the title keeps closing; the closed lists
carry nothing new.** Whatever records the frame's clear and bind - `targets set`
moves two per close - is recording into lists that are not the ones being closed,
so `OfferFrame` has nothing to hand over and the host presents from an empty
delta. The next question is therefore narrow: which list is the recording going
into, and who closes it.

### The present hook fires, and the plane changes shape half a second in

```
17:48:37 present 1 sees count 1 planes 0x1475e7300 first 0x71f37e2000, list known, its target 0x0, 585 closes, 0 targets set
17:48:37 present 2 plane 0 at 0x71f38f1750: 71f37af000 0 0 0 0 0 0 0
17:48:37 the presented frame is list 0x71f37af000, its plane is 0x71d6480000
17:48:37 the presented plane is what the window shows resource=0x71d6480000 draws=0 clears=1
17:48:38 present 600 sees count 1 planes 0x71f38f16c0 first 0x65e8d3d000, list missing, its target 0x0, 1024 closes, 801 targets set
17:48:38 present 3 plane 0 at 0x71f38f16c0: 65e8d3d000 1 1475e0de0 71f38f16a0 71f38f1670 0 0 0
```

All three conditions that used to be candidates are visible, in this order:

- `count` and `planes` are never zero: `count 1`, and `planes` is a real pointer.
  So the present does arrive through `d3d12.CommandQueue` slots 32/35.
- The list is `known` for the first few presents and the hook publishes the target
  it found - `the presented frame is list 0x71f37af000, its plane is 0x71d6480000`
  - and the window shows that resource. **The hook was never broken; it was never
  given a list with a target before this build.**
- Then the plane's first qword becomes `0x65e8d3d000`, which is the object
  `d3d12.Device slot 80` hands out (the display/pacing object), and every present
  from then on reads `list missing`. There are two present shapes and the title
  switches to the second one within half a second.

`LastTarget` is zero only on the very first present, which is honest: no target
had been resolved yet (`0 targets set`).

### The interface the title asks for is `ID3D12PipelineState` (2026-12-01, 18:00)

Read out of the title's own image, not from a guess: rva `0x61E06B8` in
the title's executable is `.rdata+0x61df4b8` and the sixteen bytes there are

```
f3305a7624f66f4ca828ace948622445   {765A30F3-F624-4C6F-A828-ACE948622445}
```

which is `IID_ID3D12PipelineState`. So the `d3d12.Device` slots this loader has
been answering as generic interface requests are how the title asks for a
*pipeline state object*:

```
call d3d12.Device!#86#1 caller 0x6e740ceb54 return 0x142479a8d args 0x71f38b4000 0x65d3038ae0 0x1461e06b8 0x65d3038b08
call d3d12.Device!#67#1 caller 0x6e71f9685c return 0x1424800db args 0x71f38ec000 0x68177048f8 0x1461e06b8 0x6ef5029d28
```

`(this, source, &IID_ID3D12PipelineState, out)`. The loader answers with
`HleObjectNew("d3d12.Device.iface.f3305a76", 160)` - a fake object whose only
resemblance to a pipeline state is its address - and the title then passes that
fake to `SetPipelineState` on every frame, which is why the host has 10,241 real
states and none of them is the one the draw needs.

That also explains the 32 bytes the title copies out of the pointer immediately
before the call: it believes it holds a state object with real contents.

The fix is not to refuse this IID, which was the plan until the bytes were read:
it is to mint a `d3d12.PipelineState` and record the description it is given.

### The picture is black, and the log says why

The screencap is 89.2% pure `#000000`; the next colours are near-black dither and
a 0.2% `#303030` band, which is the system bar. Every list the host runs logs
`draws=0 clears=1 colour=Some([0.0, 0.0, 0.0, 0.0])` at `extent=3840x2160`: the
target it shows is one the title cleared to transparent black, and in this run
**not one taken list carried a draw** (48 run lines, all `draws=0`). The 60-to-291
draws of the earlier run are not being taken here, which is a second symptom of
the same freeze: the draws live in the lists that are never closed.

## The pipeline-state chain, end to end (2026-12-01, 18:00-18:20)

This is the sequence that turned "black screen, 10,241 states, none used" into a
target whose every pixel can be read back. It is here in order because each step
only makes sense after the one before it.

### 1. The title asks for `ID3D12PipelineState` through the device extension

Read out of the title's own image: rva `0x61E06B8` in the title's executable
is `{765A30F3-F624-4C6F-A828-ACE948622445}`, `IID_ID3D12PipelineState`. The
`d3d12.Device` slots this loader answered as generic interface requests are how
the title asks for a pipeline state:

```
call d3d12.Device!#86#1 args 0x71f38b4000 0x65d3038ae0 0x1461e06b8 0x65d3038b08
call d3d12.Device!#67#1 args 0x71f38ec000 0x68177048f8 0x1461e06b8 0x6ef5029d28
```

`(this, source, &IID_ID3D12PipelineState, out)`. The loader minted
`HleObjectNew("d3d12.Device.iface.f3305a76", 160)` for both and the title kept the
fake - same out slot on all fourteen calls - then passed it to
`SetPipelineState` every frame. The call site proves the numbering is right:

```
49 8b 06              mov  rax, [r14]
4c 89 f1              mov  rcx, r14
ff 90 c8 00 00 00     call qword ptr [rax+0xC8]      ; 0xC8/8 = 25, SetPipelineState
```

and the arguments around it are the real ones - `#20` carries 4 (TRIANGLELIST),
`#34` a `d3d12.RootSignature`, `#25` the fake state.

### 2. The create is a stream, not a description

With the create implemented - mint a `d3d12.PipelineState`, copy the source, hand
it over through the same callback slot 57 uses - the source turns out to be
`{size = 0x2B0, pointer}`: a `D3D12_PIPELINE_STATE_STREAM_DESC`, 688 bytes.

### 3. The host cannot read a stream as a description

Handing those 688 bytes to the host's 0x248-byte graphics-description parser does
not fail: the render thread hangs inside `building the title's pipeline state
bytes=688` and never returns. The panic hook added the same hour proves it is a
hang and not a death - zero `panic on thread` lines. `build` now refuses anything
that is not 0x248 bytes and says so, which converts the hang into a named skip.

### 4. A stream walk, and the walk's own check

The walk copies each subobject into the same 0x248-byte description the host
parses, and names every tag it meets. The first version used eight bytes before
every payload; the stream's last subobject proves that wrong - 680 + 4-byte tag +
4-byte payload = 688 exactly - so a payload without a pointer follows its tag at
four bytes. With that fixed the greedy walk lands exactly on the stream's length,
and the fallback segmentation search (every legal wall that ends on the length,
scored by repeated subobjects) only speaks up when the two disagree.

The sequence this title's streams carry, from the log:

```
root signature(8) vertex shader(16) pixel shader(16) domain shader(16)
hull shader(16) geometry shader(16) blend(264) pixel shader(16)
root signature(8) pixel shader(16) sample mask(4) rasterizer(44)
depth stencil 1(64) root signature(8) root signature(8) primitive topology(4)
render target formats(36) ...
```

Repeated root signatures and pixel shaders are not a single graphics pipeline, so
this walk may still be reading an Xbox stream that differs from the header's - but
it now ends on its own length, and the sizes it used are printed with it.

### 5. The draws do not run, and the target is read back (corrected 2026-12-01, 23:40)

An earlier version of this section said the executor "issues hundreds of draws per
list". **That was never true.** The numbers it quoted — `draws=687`, `draws=699` —
come from `the title's list, by kind of command`, which counts slot 12 and 13
occurrences in the *recorded* list (`render.rs:267`). They count the draw commands
the title recorded. They never counted the draws the host issued.

What is true is that the list carries about 660 draw commands and the executor
issues none of them. `Report.draws` — incremented only where a `vkCmdDraw` is
actually recorded (`frame.rs:586`) — is zero on every list:

```
the title's list ran commands=11179 draws=0 unstated=0 unpiped=1 clears=1
skipped=666 filled=true detail=build 20261201T234025Z refused count 3 instances 1
start 0 indexed false buffers 0 views 0 state 0x71d63a3000 target R8G8B8A8_UNORM
first none head unreadable
```

Three guards stand between a recorded draw and a `vkCmdDraw`, and each now has a
counter: no state bound (`unstated`), a state bound that this host never turned
into a pipeline (`unpiped`), and the draw that ran (`draws`). Every list reports
`unpiped=1`: the recording does carry the bind the draw expects, and the pipeline
is the piece that is missing. A refused draw is named in `draw_detail` so the
number it would have drawn is on the record too — here 3 vertices, one instance,
no index buffer, no vertex buffers, a fullscreen triangle.

`target_summary` copies the target back, sums it, and reports it in one line:

```
what the title's target actually holds resource=0x71d63c0000 presenting=0x71d63bf000
extent=3840x2160 black=8294400 total=8294400 dominant=#000000 sample=000000 ...
```

**All 8,294,400 pixels are exactly black**, and the only thing that touched them
was one clear of `[0.0, 0.0, 0.0, 0.0]`. So the picture is black because nothing
is drawn into it — not because a draw produces the wrong colour.

### 6. The stream walk, corrected, and the wall behind it (2026-12-01, 23:45)

The 688-byte stream is a header-form stream after all; two sizes in the walk's
table were wrong, and the byte dump made that arithmetic instead of a search:

- `blend` is **0x148**, not 0x108 — eight `D3D12_RENDER_TARGET_BLEND_DESC` entries
  of 40 bytes plus the two leading enables, and the dump shows that period
  (`02 01 01 02 01 01 04 0f` repeating every 40 bytes from 156 to 476).
- `depth stencil 1` (tag 21) is **0x38**, not 0x40: `D3D12_DEPTH_STENCIL_DESC1`,
  the 0x34 description plus `DepthBoundsTestEnable` and its padding. Only at 0x38
  does the next tag land on 17, the sample description.

With those corrected the greedy walk ends exactly on 688 with no search:

```
root signature(8) vertex shader(16) pixel shader(16) domain shader(16)
hull shader(16) geometry shader(16) blend(328) sample mask(4) rasterizer(44)
depth stencil 1(56) sample description(8) input layout(16)
primitive topology(4) render target formats(36) depth stencil format(4)
```

Fifteen subobjects, each named once, every one decoding to a sane value: root
signature `0x71d6391000`, vertex program `0x14688e13c`/992 bytes, pixel program
`0x14688fc6f`/964 bytes, three empty stages, FillMode 3 with CullMode 1, topology
3, one `R8G8B8A8_UNORM` target, depth format 20 (`D32_FLOAT_SX24_UINT`). The three
root signatures and three pixel shaders an earlier run printed were the walk
landing wrong, not the title's stream being unusual.

The pipeline then fails one stage later, and this is the wall:

```
the title's pipeline state could not be built state=0x71d63a3000
error=translating the vertex stage: parsing the DXIL container: the container did not parse (code -4)
```

Both programs are well-formed `DXBC` containers — version 1, sizes 0x3e0 and 0x3c4
matching the lengths the stream declared, seven chunks each:

```
vertex: SFI0@60+8 ISG1@76+52 OSG1@136+96 PSV0@240+204 HASH@452+20 DXIL@480+484 PRIV@972+12
pixel:  SFI0@60+8 ISG1@76+96 OSG1@180+52 PSV0@240+192 HASH@440+20 DXIL@468+468 PRIV@944+12
```

But the `DXIL` chunk holds no bitcode. The bitcode magic `BC C0 DE` appears
nowhere in either blob; the chunk is 484 bytes of metadata that starts with
`DxilProgramHeader` (version `0x00010066`, DXIL 1.6), continues into an `XDAT`
section, and ends on the four bytes `NOBC`. The one zlib stream in it decompresses
to 1245 bytes beginning `FSSM` — a shader state map padded with `0xDEADBEEF`, not
LLVM bitcode. The container was stripped of its code before the title ever saw it.

So `dxil-spv` cannot translate these programs, and no amount of parsing will make
it: the bytes it needs are not in the blob. **The title's own shaders cannot reach
the phone's GPU from what the title hands us.** The picture therefore cannot come
from translating the title's shaders as they arrive; proving the draw path needs a
program this host can compile, substituted for the title's, and the real path for
the title's content needs its GPU code from wherever the Xbox build put it.

### 7. The executor is proved, and the title's code is not in the dump (2026-12-02, 00:05)

**The draw path works.** With a program this host compiles standing in for the
title's stripped container, the executor builds a pipeline, binds it, issues
`vkCmdDraw` with three vertices, and writes every pixel of the title's own
3840x2160 target:

```
the title's pipeline state is ready state=0x71d6375000
the title's list ran commands=12528 draws=1 unstated=0 unpiped=0 clears=1
  detail=... count 3 instances 1 ... pipeline [R8G8B8A8_UNORM] target R8G8B8A8_UNORM
```

The substitution is `victory_dxil::translate_or_substitute`: when a container is
stripped (`NOBC` present, `BC C0 DE` absent) it translates this host's own
`TRIANGLE_VS`/`TRIANGLE_PS` for the same stage, and the caller logs
`the title's container carries no code; drawing with this host's own program`.
The stage is read from bit 16 of the container's program header, so the vertex
program is replaced by a vertex program.

**The self-test makes it visible.** `VICTORY_TEST_CLEAR=RRGGBB` in
`files/victory/loader.env` forces every clear the title records to that colour
(`vulkan::frame::set_test_clear`, inert unless set, announced at startup). The
same run then reads back two different targets one list apart:

```
before the draw:  black=0       alpha=8294400 total=8294400 dominant=#ff00ff
after the draw:   black=8294400 alpha=8294400 total=8294400 dominant=#000000
```

Every pixel magenta, then every pixel `(0,0,0,1)` — the fixture's zero tint
(`float4(tint.rgb * glow, 1.0)` with no `b0` bound) painted over the whole target
by a fullscreen triangle. `alpha_written` is the counter that separates "nothing
was drawn" from "what was drawn is black": the clear writes alpha 0, the draw
alpha 1, and RGB alone cannot tell them apart.

**The hunt's first search: the code is not in the dump.** The 120 MB executable
contains no LLVM bitcode magic at all — zero occurrences of `BC C0 DE` — and its
eleven `DXBC` containers (at `0x688cd3c` onward, the region the runtime hands the
host) are the stripped metadata ones. The dump's `shaders.rpf` (411 MB) is the
console's shader archive: its entries are named like
`ms_vs_transform_positiononly_8d8b5e7b_w`, and it contains no `DXBC`, `DXIL` or
bitcode magic either, so what it holds is console-compiled code in the console's
own format. A sweep of every file under the dump (5.1 GB of the non-archive
files; the 100 GB of `.rpf` asset archives were not read) found bitcode only in
`XboxBvhBuilder.dll`, a build tool.

So the title's shaders exist on this dump only as console binaries, and the
containers the runtime passes name code that was removed at build time. Drawing
the title's picture on the phone needs either a translation of the console shader
format, or a replacement of the title's shaders with ones this host compiles.

### 8. Two kinds of pipeline state, and the console code in the heap (2026-12-02, 00:20)

With every draw replayed (the one-draw-per-list cap is gone), a list of 16384
commands reports `draws=341 unpiped=682`: the frame's draws bind two states, and
only one of them can be built.

**The image-resident state** (`0x71d63a3000` and its siblings) is created from a
688-byte stream that walks correctly; its programs are the stripped `DXBC`
containers of section 6. Substituted, it accounts for 341 draws.

**The heap state** (`0x71e0601000`, 682 draws) is created from a **584-byte**
buffer whose first 24 bytes decode as a graphics description:

```
pRootSignature 0x71f347d000
VS { 0x68178e6338, 388 }   PS { 0x68178e64bc, 188 }
```

Both program pointers are in the guest heap, not the image, and the two blobs are
contiguous (0x184 apart). The tail of that description — blend, rasterizer, render
target formats, sample count — is all zero or garbage, so only the prefix is a
description this host can read; the object is not a `D3D12_GRAPHICS_PIPELINE_STATE_DESC`
in the form the rest of it expects.

The 388-byte vertex blob, word for word:

```
4005d808 00000004 00100060 00020042 b50516a0 00000000 00000000 00000000
00000000 00000000 004c011c 00000002 07ff0000 00000000 082c0345 00000012
... e5010501 x8 ... ffffffff 00000005 00000001 ... 01510151 x8 ... 19fc0130
```

What it is not: any known container (`DXBC`, `DXIL`, `SHEX`, `SHDR`, LLVM bitcode
absent at every offset). It is not raw RDNA either as far as the encodings go — no
`s_endpgm` (`0xBF810000`), no `s_nop`, no branch patterns, and the two runs of
eight identical words are not something a compiler emits as instructions. The
word `0x4005d808` appears nowhere in the 120 MB executable and nowhere in
`shaders.rpf`, so it is computed at runtime rather than stored — a hash or a
runtime version, not a file magic. The shape reads like a table of state or
resources, not like code.

The pixel blob beside it (188 bytes) starts entirely differently:

```
effe3514 00100000 00000000 01000000 1c000000 00000000 00000000 ffffffff
```

So word zero is **per program, not a format magic** — a hash or checksum over the
program, which is what a cache key looks like and not what a container looks like.
Neither blob has an instruction prologue at any offset, and neither ends on the
terminator an ISA would use (`s_endpgm` 0xBF810000 for GCN/RDNA).

**Conclusion for the translation track:** these two blobs are not shader machine
code in a recognisable encoding. They read like a runtime key plus a table, which
is consistent with the GDK's D3D12 keeping a shader *identifier* in memory and
resolving the actual code elsewhere — code the phone does not have. Lifting this to
SPIR-V has no floor from these samples: there is nothing here to lift. The track
would have to start from the console ISA in `shaders.rpf`, and that is a
disassembly project, not an extension of this one.

The game's code stays out of the repository: the captures live in `I:/tmp`
(`blob.hex`, `desc.hex`, the run logs). Only the decoded words are recorded here.

### 9. The phone shows the stand-in's pixels (2026-12-02, 01:40)

The stand-in is assembled on the device, per state, from the state's own address:
WGSL through naga (`victory_dxil::stand_in`, `state_colour`), a fullscreen
triangle in the vertex stage and a flat colour in the pixel stage. A state whose
program is a stripped container is drawn with it, and the log names the state and
its colour once:

```
this state's own program cannot be translated; drawing its stand-in
  state=0x75b9466000 stage=vertex colour=#3cf2cd
this state's own program cannot be translated; drawing its stand-in
  state=0x75b9466000 stage=pixel colour=#3cf2cd
the title's list ran commands=16384 draws=341 unstated=0 unpiped=682
what the title's target actually holds resource=0x75b94a0000 ... extent=3840x2160
  black=0 alpha=8294400 total=8294400 dominant=#3df2ce
```

**`black=0` for the first time.** The target holds a colour, and `screencap`
reads the same colour from the phone's display (61, 242, 206) — the stand-in's
program is running on the phone's GPU and its output is what the panel shows. The
state that cannot be substituted (the heap identifier state, section 8) accounts
for the 682 draws that are still skipped.

The picture is one flat colour because every draw is a fullscreen triangle: the
last state to draw owns the screen. Per-draw variation (a smaller quad stepped per
draw) is what turns this from a colour into a diagram of the frame's passes.

### 10. Scoping the console shader track (2026-12-02, 01:45)

The question this section answers is whether lifting the title's console shaders to
SPIR-V is a project or a research gamble. Four things had to be established; one is
answered and three are blocked behind extracting a single entry from the archive.

**Answered — how many programs exist.** `shaders.rpf` holds **5,575 distinct
program names**:

| prefix | count |
| --- | --- |
| `PS_` | 2,537 |
| `CS_` | 1,525 |
| `VS_` | 1,479 |
| `DS_` | 21 |
| `GS_` | 13 |

Names carry a per-program hash and a wrapper tag, e.g.
`CS_1813527e_Wrapped`, `VS_AlphaTransmissionFullScreenTri_4f16bf6c_Wrapped`. There
are no hull or mesh shaders at all, and compute is the second-largest group — a
detail worth knowing before anyone assumes this is 5,575 graphics permutations.

**The archive holds no plaintext code.** A signature sweep of all 411,695,600
bytes: `s_endpgm` (`0xBF810000`, the word every GCN/RDNA program ends on) appears
**once**, `s_nop` 1,673 times (indistinguishable from chance at this size), and
`DXBC`, `DXIL` and LLVM bitcode appear **zero** times. There are 6,594 zlib headers
in the file. So whatever the console code is, it is inside compressed or encrypted
entries — there is nothing to characterise by scanning.

**The entry table did not yield in the time-box.** RPF9's header gives three
values at the top (`34368`, `34352`, `160`) and a per-archive hash; the name table
is a run of length-prefixed names (`VS_AlphaTransmissionFullScreenTri_4f16bf6c_Wrapped`)
starting around `0x10e3c`. Forty minutes of probing for the entry records — every
plausible base for the name offset, every 8-byte-aligned base under `0x12000`,
against three known names — produced no consistent record layout. That is the
signal to stop, per the time-box: the archive needs its format read properly
(entry table, and possibly per-entry encryption, which GTA V RPFs support), not
guessed at.

**Blocked — the encoding, the instruction set, and one decoded instruction.**

 The
archive is RPF9 (magic `0x52504639` at byte 0, 411,695,600 bytes) with
length-prefixed names in a name table and **zlib-compressed entries**: roughly 900
deflate streams appear in the first 32 MB alone and no raw shader binary is visible
anywhere in it. So the code cannot be described until an entry is located through
the entry table and inflated, and that means implementing the RPF9 table — the
first hour of this track — before any of the three ISA questions can be answered
with evidence rather than a guess. This document does not guess at encodings.

**What that already implies for the decision.** A track that starts here has to
clear two walls, not one: an RPF parser and a decompressor (a day, known format,
no research), and then a disassembler for whatever the decompressed blob turns out
to be (unknown until the first blob is in hand). The 5,575-program count is the
scale of the second wall if it is machine code — 5,575 small programs, not one
large one, which is why the first decompressed blob decides the track: if it is a
known ISA, the work is a decoder plus a library of shader semantics; if it is not,
there is no plan to write.

### The build pipeline has a gate now (2026-12-01, 18:28)

Four times in one night cargo rebuilt and the phone ran a previous build: the copy
into `jniLibs`, the strip or the repackage step silently did not happen, and the
log said `BUILD SUCCESSFUL` at every one of them. `I:/victory-build/build_app.sh`
now makes that impossible to reach:

- every build gets a name, `VICTORY_BUILD_STAMP=$(date -u ...)`, exported before
  cargo and compiled into `victory_gpu::BUILD_STAMP`;
- the script greps the staged `libvictory_android.so` for that stamp and exits 3
  if it is missing;
- it deletes the APK before gradle (the stale-tail lesson), repackages, and greps
  the library **inside the APK**; missing, it exits 4 and installs nothing;
- `verified: the APK carries <stamp>` prints before `adb install -r` runs.

A run then proves itself in one line: `the renderer is drawing
build=20261201T233006Z` is emitted from `render.rs` every three-hundredth frame,
so the log says which build is executing without anyone asking a second question.

### An event that never reaches the log, at one callsite only (2026-12-01, 18:30)

Worth recording because it cost an hour and will otherwise be rediscovered. At
`frame.rs:576` the executor increments `report.draws` and, immediately beside it,
emits `tracing::info!`. The counter runs - 651 to 723 per list - and the event
never appears in a streamed logcat capture, while `tracing::info!` from `build`
(twelve lines above, same file, same module, same thread) appears on every frame,
and `tracing::info!` from `render.rs` appears too. The build stamp proves the
running binary is the one that was installed, so this is not a stale artefact; the
counter and the log line are in the same block, so it is not a branch. The working
assumption from here: carry the numbers on `Report` and log them from `render.rs`,
where events demonstrably reach the log, rather than from that callsite.



The junction script that moved the build trees to `I:` used
`Remove-Item -Recurse -Force` before creating each junction, so the configured
trees - `build.ninja`, `CMakeCache.txt`, every FEXCore object - were deleted rather
than moved. This is the command that rebuilt `build-bridge` from source, and it is
the one to use again:

```
export ANDROID_NDK_HOME="<worktree>/.android-tools/android-ndk-r27c"
C="<worktree>/src_zip/cool_fox-main/scripts/android/fex"
cmake -G Ninja -S <fex> -B <fex>/build-bridge   -DCMAKE_TOOLCHAIN_FILE=<repo>/android/ndk-arm64.toolchain.cmake   -DCMAKE_BUILD_TYPE=Release   -DBUILD_FEXCONFIG=False -DBUILD_THUNKS=False -DENABLE_LTO=False   -DENABLE_JEMALLOC_GLIBC_ALLOC=False   -DCMAKE_CXX_FLAGS="-include $C/libcxx-atomic-ref.h -include $C/libc-compat.h"
cd <fex>/build-bridge && ninja victoryloader
```

Three things in there are not optional on this machine:

- **`-DENABLE_JEMALLOC_GLIBC_ALLOC=False`**: `External/jemalloc_glibc` is a
  submodule that is not checked out, so the default `TRUE` fails the configure at
  `add_subdirectory(External/jemalloc_glibc/)`. `Probe` links `JemallocDummy`.
- **The two forced includes**: NDK r27c's libc++ has no `std::atomic_ref`, and
  `FEXCore/Utils/SpinWaitLock.h` uses it, so `-include libcxx-atomic-ref.h` and
  `-include libc-compat.h` (from `src_zip/cool_fox-main/scripts/android/fex/`) are
  what make the FEXCore sources compile at all.
- **`ANDROID_NDK_HOME` as a Windows path**, so the repo's
  `android/ndk-arm64.toolchain.cmake` resolves the NDK.

The host side then needs the same cmake environment for the crates that build C++
through cmake: `CMAKE_MAKE_PROGRAM` pointing at ninja, `CMAKE_GENERATOR=Ninja`,
`CMAKE_TOOLCHAIN_FILE` at the repo's NDK wrapper, and `ANDROID_ABI`/`ANDROID_PLATFORM`.
Without them `dxil-spirv-sys` fails with `unable to find a build program
corresponding to "Ninja"` and `CMAKE_CXX_COMPILER not set`.

## The build environment, exactly as it has to be

C: is full - the person's 900 GB is on that volume - and three writes were
truncated mid-file by it: `Probe/loader.cpp` (restored from
`bringup-backup/loader-0528-draws.cpp`), the build script (recreated), and this
file (restored from the drive copy at `~/.capy/drive/user-hxck3d/bringup-state.md`
plus the two sections above). Everything that can move has moved to `I:`, 267 GB
free:

- Junctions: `.scratch/fex/build-bridge`, `.scratch/fex/build-android`, the repo's
  `target` and `android/app/build` point at `I:/victory-build/`.
- `build_app.sh` lives at **`I:/victory-build/build_app.sh`**; run
  `sh I:/victory-build/build_app.sh` (`--host` for the Rust side alone). It
  exports `CARGO_TARGET_DIR="I:/victory-build/target"` and
  `TMP`/`TEMP`/`TMPDIR="I:/tmp"`.
- **The loader and the device harness are outside this repository.** A
  byte-for-byte backup of uncommitted work is kept at
  `~/.capy/drive/captain-captain/handoffs/xbox-port-runtime/` — `loader.cpp`,
  `run33.sh`, `run-container.sh`, `playstart.py`, with hashes and provenance in
  that folder's `README.md`.
- **The NDK tool for a cargo build script must be a Windows path ending in
  `clang.exe`.** `CC_aarch64_linux_android` and `CXX_aarch64_linux_android` as the
  bare names (`clang`, `clang++`) or as MSYS paths (`/c/...`) both fail with
  `ToolNotFound: failed to find tool`, and only on a **clean** build, because an
  incremental one reuses the cached object. `blake3` and `dxil-spirv-sys` are the
  two crates that hit it.
- Anything that still writes a real C: path - the APK's `jniLibs`, the working tree
  itself - fails until the person frees space there.

### The build gate, and why it exists

Four times in one night cargo rebuilt, the copy into `jniLibs` or the strip or the
repackage silently did not happen, and the log said `BUILD SUCCESSFUL` while the
phone ran the previous build. `I:/victory-build/build_app.sh` makes that
unreachable:

- every build is stamped: `VICTORY_BUILD_STAMP` is exported, `victory_gpu::BUILD_STAMP`
  is a compile-time constant built from it, `render.rs` prints
  `the renderer is drawing build=<stamp>` every 300th frame, and the script greps
  the staged `.so` for the stamp before packaging;
- the APK is deleted before gradle runs, and the script greps the library *inside*
  the packaged APK afterwards;
- it exits 3 or 4 instead of installing when either grep fails, and prints
  `verified: the APK carries <stamp>` when it will.

So a run whose log does not carry the stamp that the build printed is not the run
that was built. That is the rule that ended the stale-artefact class of defect.

### The self-test: one command, one known-good answer

```
printf 'VICTORY_TEST_CLEAR=FF00FF
'   | { adb push /dev/stdin /data/local/tmp/loader.env; }   ; adb shell "run-as com.victory.android sh -c 'cat /data/local/tmp/loader.env > files/victory/loader.env'"
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
adb shell am force-stop com.victory.android && adb logcat -c
adb shell am start -n com.victory.android/android.app.NativeActivity
```

`VICTORY_TEST_CLEAR=RRGGBB` forces every clear the title records to that colour
(`vulkan::frame::set_test_clear`; inert unless set, announced at startup with
`the clear is forced for this run: this is the self-test, not the title's picture`).
A healthy build then prints, in order:

```
the renderer is drawing build=<the stamp the build printed>
the title's pipeline state is ready state=0x...
the title's list ran commands=16384 draws=341 unstated=0 unpiped=682
what the title's target actually holds ... black=0 alpha=8294400 dominant=#ff00ff
```

`black=0` with a dominant colour equal to the forced clear is the executor
working: the target holds a colour, the readback saw it, and no draw has written
over it yet. With stand-ins enabled, the dominant colour becomes the state's
stand-in colour and stays there. Remove the line from `loader.env` when done — an
unset switch is the default run, and the default run must never be the self-test.

## Protocol

**Read first, in this order:** this file; `docs/android.md` § "Executing the
title's x86-64 code" for what FEXCore needs from the loader; the newest two
`runNNN.log` files in the port scratch tree (see "Where things are"). The "Tried
and refuted" section is the one that saves a session.

**Before you stop — including when you are out of context — do all three:**

1. Regenerate the stop from the run log:
   `python3 scripts/android/bringup-state.py <newest.log> <older.log>... --write docs/bringup-state.md`.
   It reads the stop, the staging dump, the trap site and the unwind; it does not
   guess.
2. Add every new refutation to "Tried and refuted" with the log line or the rva
   that refutes it. Never delete one; if a later run overturns it, record the
   overturn beside it and keep both.
3. Rewrite "Next three steps" so step 1 is what you would do next, and move
   anything you ruled out.

A claim in this file without a log line, a source line, or an rva is a guess.
Mark it as one.

## Current stop

<!-- current-stop:begin -->
*Generated by `scripts/android/bringup-state.py` from `run291.log` (2026-11-30 21:43). Do not edit between the markers; regenerate.*

- **Guest address:** fault at `0x20c483482078c08d`; guest RIP `0x6dcc7c481e`. No `trap byte` line in the log.
- **Guest calls:** `976856`.
- **The evidence line:** `loader: guest stopped on signal 11 at address 0x20c483482078c08d after 976856 calls (host thread 4409)` - from `run291.log`.
- **Unwind from the fault (rva):** `0x1b332cb` <- `0x55ea224` <- `0x1d40111` <- `0x5af54a5` <- `0x3da1b38` <- `0x3da1720` <- `0x22085b2` <- `0x220f4ce` - from `run291.log`.
<!-- current-stop:end -->

### Current stop, 2026-12-04 06:30Z (XBOX-10 — three minutes of the title, and it never leaves its clear)

**The question nobody had asked, answered: over three minutes the title presents opaque black and
nothing else.** Run `window43`, build `20261204T061959Z`, 180 s with the spike off:
`presenting frames=11673 fps=55.5 … lists=55734 ran=55733 waiting=8` — **55,733 of 55,734 lists ran,
about five per frame at 55 fps**, against the 20 lists a 60 s window had shown, so the earlier "the
title is quiet" reading was only ever a window that was too short. Every one of the **95** samples of
the presented target is uniform: `black == total`, `dominant=#000000`, 8,294,400 pixels, `alpha`
written on all of them. The end capture is 99.83% `(0,0,0)`. The refusal census is unchanged and small —
6x `no render target`, 4x `depth attachment`, 2x `target 0xa80004007ec000 unrecorded`, 1x `state
unrecorded`, 1x DXIL `code -4`, all of them at state creation, not per frame — so the black is **the
title's own clear with nothing drawn past it**, not this host dropping its geometry frame after frame.

**Two instruments were needed to say that, both worth keeping.** The non-uniform monitor: the target
sample now gets its own `warn!` line when `summary.black != summary.total`, so content announces itself
and a uniform frame never masquerades as progress. And the window length: a 12 s capture is before the
title's first present (~26 s), and a 60 s window is before its loop is warm — **a run shorter than a
minute says nothing about a title's frame loop.**

**The pattern, as a standing warning for whoever reads this next.** This night's three bugs were one
habit: **a value captured once and trusted forever.** `show()` invented a sampler once and used it for
every view (its fields matched the working one exactly, so comparing them never found it); `reflect.rs`
read the push-constant size out of the wrong operand once and every push obeyed it; the present path
set `title_view` on first sight and the display kept that answer. Each cure was to make the value
follow the thing it describes — the sampler made with the image, the decoration read from its own
operand, the view the frame actually names — and each was found only by printing the number that would
disagree. Expect the fourth instance of this shape.

**A brief I gave and then withdrew.** The display path already followed the frame's target; the
capture's timing was the fault, and the measurement said so before the change was made. Do not re-open
"follow the most recent target" as if it were unfinished.

### Current stop, 2026-12-04 06:25Z (XBOX-10 — superseded by the block above)

**The surface carries the title's own target, and its content is opaque black: that is the title's
clear colour, not a failed sample.** The chain, every link measured in `window42` (build
`20261204T061335Z`): the title presents (`the title presented; this host draws the frame presents=N
width=3840 height=2160`), the display pass then logs `title=true overlay=true title_clear=true` from
frame 1560 to the end of the run (before that, and rightly, `title=false overlay=true`), the target the
present names reads `resource=0x75b8005000 extent=3840x2160 black=8294400 alpha=8294400 total=8294400
dominant=#000000`, and the captures at 30 s and at the end of the run are 100% `(0,0,0)` against the
overlay's `(229,148,217)` at 12 s. Alpha 255 on all 8,294,400 pixels is what separates "the title
cleared its target to black" from "the sample returned nothing": a zeroed sample would be transparent
over the overlay, and the overlay is nowhere in the picture. **The first pixel of the title's own frame
is therefore on the phone's screen — a black one, because black is what the title clears to and its
geometry is still refused.**

**The display path already followed the frame; the missing evidence was a capture taken too early.**
The drain hands `show()` the image the last present *named* (`bridge::presented()`), falling back to
the draining list's target, and holds the previous title view when a frame names neither — which is the
behaviour asked for. What was wrong was the reading, not the code: the harness's 12 s capture lands
before the title's first present (~frame 1560, about 26 s in), so the only picture anyone had looked at
was correctly showing the overlay. The 30 s and end captures settle it.

**What the title's frame still lacks, in the census's own numbers:** 6× `slot=50 no render target this
host can bind`, 4× `slot=50 a depth attachment is bound; this host draws colour only`, 2×
`slot=50 target 0xa80004007ec000 unrecorded`, 1× `slot=25 state … unrecorded`, 1× `slot=25 … the DXIL
container did not parse (code -4)`. The drain does run (`drew=1`, `drew=2`, `targets=1`,
`unpiped=4`), so the picture is black with a working presenter and refused draws, not a dead path.

**The pattern behind tonight's three bugs, worth naming because the fourth is coming.** Each was **a
value captured once and trusted forever**: `show()` invented a sampler once and used it for every view
(the struct matched field for field, which is why comparing it never found it); `reflect.rs` read the
push-constant size out of the wrong operand once and every push used it; the present path set
`title_view` on first sight and the display kept that answer. The cure each time was to make the value
follow the thing it describes — the sampler that came with the image, the decoration read from its own
operand, the view the frame actually named — and to print the number that would disagree. A fresh
session should read any "it worked once" as this shape.

**Cold start.** Build `20261204T061335Z`; the loader changes are in `Probe/loader.cpp` (slot 133 reports
placed resources; `D3DWriteView` and the placed path print what they were given) and `Probe/bridge.cpp`
(`resource reached the bridge` counter), both in the FEX tree at
`.capy/worktrees/jam_01M8D9QJ0AGWVPD9632C4ES040/.scratch/fex`, pre-instrument copy
`~/.capy/work/xbox-shaders/loader.cpp.before-views`. A loader change needs the **full** gate
(`sh build_app.sh`, no pipe): `--host` does not rebuild `libvictoryloader.so`, and the stamp guard
refuses any APK whose packaged `.so` is not that build. Host instruments: `bridge.rs` (`on_resource`
per call), `render.rs` (table entries with shapes), `frame.rs` (the bound view's 32 bytes, its decoded
id, the pointer read with its garbage control, byte-compare against known descriptions). Device config
verified pristine (`b5baf1db247b1d3cd45c1380f95b7128` / `0f94a8fac7cdf90964ef2a75168fee6f`).
**Next session's first job is depth** (4 refusals per run), then the DXIL `code -4` state.

### Current stop, 2026-12-04 06:20Z (XBOX-10 — superseded by the block above)

**Three outcomes, and the first one is engineering that landed, not an experiment.**

1. **The reporting gap is closed, and it was in two places.** The placed path (HLE slot 133) never
   called `VictoryLoaderResource` at all — that is where the title's render-target pool lives, so the
   host's table held only what the few committed resources gave it. It now reports, with
   `D3DResourceBytes` as the size. And the five-of-seven question is answered by counting at all three
   points in one run: **41 committed/placed at the bridge, 41 at the host, 0 lost** (`window42`,
   build `20261204T061335Z`), against 2 at the host before. The host's table went from **2 resources
   to 29**, and the two texture descriptions in it are still byte-identical to the loader's.
2. **The drain is no longer empty, and the title's draws run.** The frames now record
   `the frame's drain took=5 entries=5 lists=5 batched=5 draws=2 drew=2 unpiped=4 targets=1 refused=0
   skipped=10` and `took=6 … draws=1 drew=1 targets=1`, where every sampling line before this one read
   `took=0 … why=empty`. `the title's view is drawn by a sampler` appears once, which is the first time
   a title view reached the display path at all. What is still refused is the residue the census named:
   6× `no render target this host can bind`, 4× `a depth attachment is bound`, 2×
   `target 0xa80004007ec000 unrecorded`, 1× `state … unrecorded`, 1× the DXIL `code -4`.
3. **The pointer read fails the standard, so the layout is not guessed.** `described=0x1461ecdb0`,
   `pointer_readable=true`, `pointer_matches=0`, and the 56 bytes are
   `45eb1f70 00000001 41f76eb0 00000001 4127f500 00000001 422106e0 00000001 458495c0 00000001 …` —
   interleaved floats and ones (`0x45eb1f70` ≈ 7531.86, `0x41f76eb0` ≈ 30.9), not a resource
   description: dword 0 would be 1172963184, not a dimension. **So the title's record layout stays
   unknown, and nothing is synthesized from it.** It did not need to be: point 1 made the bind resolve
   without it.

**What the picture shows, and what it does not.** The capture is still this host's overlay fill —
`(229,148,217)` over 99.83% of the 3120×1440 surface, `display pass … title=false overlay=true`. The
title's draws now run into its own targets, and one title view reached `show()`, but the window still
does not carry the title's picture: the presenter is not being handed a title view on the frames that
matter, and `title_clear=false` says the title's clear colour is not on the glass either. **That is the
next step, and it is now a display-path question rather than a resource-table one:** `self.title_view`
is set once and cached, so work out why the drain's target reaches `show()` only once, and whether the
tint a title view is shown with is the one its `CLEAR_TARGET` named.

**State that a fresh session needs.** Build `20261204T061335Z` is installed; the loader changes are in
`Probe/loader.cpp` (slot 133 reporting, plus the view/placed prints) and `Probe/bridge.cpp` (the
`resource reached the bridge` counter); the FEX tree is
`.capy/worktrees/jam_01M8D9QJ0AGWVPD9632C4ES040/.scratch/fex`, its pre-instrument copy is
`~/.capy/work/xbox-shaders/loader.cpp.before-views`, and a loader change needs the **full** gate
(`sh build_app.sh`, no pipe) — `--host` does not rebuild `libvictoryloader.so`. Host instruments are in
`bridge.rs` (every `on_resource`), `render.rs` (every table entry with its shape) and `frame.rs` (the
bound view's 32 bytes, the decoded id, the pointer read with its garbage control, and the byte-compare
against known descriptions). Device config verified pristine after the run
(`b5baf1db247b1d3cd45c1380f95b7128` / `0f94a8fac7cdf90964ef2a75168fee6f`).

### Current stop, 2026-12-04 06:15Z (XBOX-10 — superseded by the block above)

**The three questions the loader instruments were built to answer, answered, and none of them is the
answer the plan expected.**

1. **No view-creation call produces `0xa80004007ec000`.** The 32 bytes at the handle the title binds
   are `461ecdb0 00000001 | 007ec000 00a80004 | 00010981 00000000 | 00000000 00000000` — that is,
   qword 0 = `0x1_461ecdb0`, a pointer; qword 1 = `0xa80004007ec000`, which is what `view_resource`'s
   `*(view + 8)` hands the host as a "resource"; qword 2 = `0x10981` for one view and `0x20981` for
   the other. A record this loader writes is `{uint32 kind; uint32 pad; uint64 resource; uint64 extra}`
   with `kind` in 1..6, so the first dword `0x461ecdb0` rules it out by inspection. **These are the
   title's own records, not loader views, and `+8` is title data.**
2. **The two address ranges are disjoint, which is why nothing matched.** The loader's 64 view writes
   land in a heap at `0x6375f1xx00` with a 32-byte stride (46 kinds 2 = SRVs, 10 kinds 3 = UAVs,
   **7 kinds 4 = RTVs**, 1 kind 5 = DSV); the handles the title binds are at `0x65eaa5xx` — the title's
   own array, `0x70` apart, which is a table of render targets, not of loader objects. **None of the 7
   `CreateRenderTargetView` calls names the id the frame binds.**
3. **Five of seven committed resources never arrive, and the count is on the host.** The host's
   `on_resource` fired **exactly twice** (`handle=0x75b7d6a000` at `0x6370600000` and
   `handle=0x75b7d69000` at `0x63725b0000`, both `bytes=33177600`, `dimension=3`) while the loader's own
   log printed seven committed resources, so the gap is in the reporting path, not in the copy. And
   **the placed path (`hle` slot 133) never reports at all**: it created **32** resources in this run
   (`resource placed, not yet reported: 0x… at 0x…`) with no callback, which is the pool the title's
   render targets most likely come from.

**What that means for the target work.** The bind is not a loader object and not a loader resource: it
is a record in the title's own render-target table whose **first qword is a pointer**
(`0x1461ecdb0`). The next single experiment is therefore to read 56 bytes at that pointer and compare
the decoded dimension/width/height/format against the two known descriptions — the same falsifying
shape as before: if it parses as a 3840×2160 texture description, the record layout is
`{pDescription, token, flags}` and the host resolves these binds by reading `+0`; if it does not, the
pointer is something else and the layout question grows. **Do not guess a layout from one qword.**

**Instruments now in the tree, all inert outside a traced run.** `Probe/loader.cpp` (`D3DWriteView`
prints kind/resource/description/extra; the placed path prints the handle and address it created,
without reporting it) — that file is the FEX tree's, and its pre-instrument copy is
`~/.capy/work/xbox-shaders/loader.cpp.before-views`. `apps/victory-android/src/bridge.rs` prints every
`on_resource` call. `render.rs` prints every table entry with its shape. `frame.rs` prints the view
handle, its 32 bytes, the decoded id, `readable`, the garbage control, a known handle's readability,
and any byte-identical entry.

**Build note.** The full gate is what a loader change needs: `sh build_app.sh`, no pipe, and the stamp
check refuses an APK whose packaged `.so` is not this build (it refused three tonight, each time
correctly). Verified stamps: `20261204T060421Z` (loader instruments), `20261204T060754Z` (view-byte
dump).

**The device is verified pristine after every run** (`b5baf1db247b1d3cd45c1380f95b7128` /
`0f94a8fac7cdf90964ef2a75168fee6f`), and `run-window.sh` now refuses to start (exit 4) unless the
device carries that pair, because an interrupted run otherwise silently becomes the next run's
baseline.

### Current stop, 2026-12-04 06:05Z (XBOX-10 — superseded by the block above)

**The title is alive and submitting; the empty drain is a filter, not silence.** A 120 s run with the
spike off (`window35`) shows `lists=20 ran=20 waiting=0`: five lists by frame 311, all twenty by frame
2,115, then quiet. The lists are substantial — `commands=42 draws=3 states=3 targets=3 clears=1
heaps=2`, `commands=32 draws=1 states=1 targets=3 clears=1` — and every command is refused *before*
batching, which is why `the frame's drain took=0 … why=empty` appears on every sampling line. The
refusal census, identical in a 60 s run (`window36`, `window39`):

| count | refusal |
| --- | --- |
| 6 | `slot=50 why=no render target this host can bind` |
| 4 | `slot=50 why=a depth attachment is bound; this host draws colour only` |
| 2 | `slot=50 why=target 0xa80004007ec000 unrecorded` |
| 1 | `slot=25 why=state 0x… unrecorded` |
| 1 | `slot=25 why=… parsing the DXIL container: the container did not parse (code -4)` |

**The host's table holds both of the title's render targets**, printed field by field as it copies:
`handle=0x75b7db9000 address=0x636e400000 bytes=33177600 dimension=3 width=3840 height=2160
format=28`, and `handle=0x75b7db8000 address=0x63703b0000` with the same shape. `resources=2` is the
whole table while the loader logged seven committed resources, so the five buffers never reach the
host — a separate, smaller gap.

**The unrecorded target is a third resource, and the host cannot read it.** `view_resource` reads
`*(view+8)`; for the two views the title binds, that value is `0xa80004007ec000` and both views
(`0x65eb0d2e90`, `0x65eb0d2f00`) decode to it. Reading 72 bytes there fails —
`readable=false`, all dwords zero — while the control fails as it must (`garbage_readable=false` for
`0xdeadbeef0000`) and a loader handle *is* readable (`known_handle=0x75b7d7a000 known_readable=true`).
So the id is not a guest address of a resource description: it is outside the window this host can
read, and **synthesising a table entry from the title's own memory is refuted**, with the reader's own
controls showing why. Do not bind an image from it.

**The routes that remain, in order.** (1) The loader-side hook: log every view creation in
`Probe/loader.cpp` with the resource argument and what is stored at `+8`, then hook the placed-resource
path so an id like this one enters the table at creation. The FEX tree is intact at
`.capy/worktrees/jam_01M8D9QJ0AGWVPD9632C4ES040/.scratch/fex` with a prebuilt `libvictoryloader.so`,
so this needs the full gate (`sh build_app.sh`, ninja `victoryloader`), not `--host`. (2) The depth
gap is the next refusal in the census and does not go away on its own — 4× `a depth attachment is
bound; this host draws colour only` — so the title's picture stays partial until a depth attachment is
handled; it comes after the target. (3) `slot=25 … the DXIL container did not parse (code -4)` is a
state the boot pair does not cover and may be the one that draws something the pair does not; it is a
shader question, and the corpus bake is already answering those in parallel.

**The instruments that produced this, still in the tree.** `render.rs`'s `refresh_tables` prints every
resource the table holds — handle, address, bytes, dimension, width, height, format — whenever the
count moves (first 24 copies). `frame.rs`'s target bind, on an id its own table lacks, prints the view
handle, the decoded resource, `readable`, `garbage_readable`, a known handle's readability, any
entries whose description is byte-identical, and the 72 bytes as dwords. Both are `tracing::info!` and
inert outside a traced run.

**One harness trap, now closed.** A run interrupted by an install never reaches its restore, and the
next run backs up the *switched* files as its baseline — which is how `window38` left the device with
`9cdb4bd8…` / `2e4a86f2…` instead of the pristine pair. `run-window.sh` now pushes the pristine pair
*first*, verifies `b5baf1db247b1d3cd45c1380f95b7128` / `0f94a8fac7cdf90964ef2a75168fee6f` on the
device, and refuses to run (exit 4) if either differs. The pair was also restored by hand and verified
after `window39`. Nothing runs two harnesses or a harness and a build at once: the overlap between
`window38` and a gate install cost that run.

### Current stop, 2026-12-04 05:37Z (XBOX-10 — superseded by the block above)

**The storage-buffer triangle is on the phone's own screen.** A screencap of the 3120×1440 display
(`window33-12s.png`) is 33.24% `#40d973` — 1,493,479 pixels, apex at the top (row y=155 is 12 px
wide, the base at y=1290 is 2,620 px wide), which is the (−0.85,−0.8), (0.85,−0.8), (0,0.8) triangle
in the D3D-correct orientation. The geometry came from the title's own baked vertex module
(`vs_boot.dxbc`, 992 bytes) read through the storage buffer: `the shader spike ran a list
attempt=the window probe, first commands=5 clears=1 draws=1 skipped=[]`, and the target it filled is
`black=43338 total=65536 dominant=#40d973`. Both halves of the memory-model claim therefore stand on
the surface, not in a readback.

**The reason the surface was black was one sampler, and it was ours.** The split is a set of three
runs that differ only in which (view, sampler) pair `show()` binds:

| what the title quad samples | on the surface |
| --- | --- |
| this host's uploaded tiles, with `Image::upload`'s sampler | the tiles (`dominant=#40d973`, `black=2941330`) |
| the same uploaded view, with `show()`'s own sampler | **100% black** (`black=4492800 total=4492800 dominant=none`) |
| the executor's target, with `show()`'s own sampler | black; and with the sample inverted, pure `#ffffff` — the sample is exactly 0 |
| the executor's target, with its own sampler | **the triangle, `#40d973` at 33.24% of the screen** |

`show()` used to invent a `VkSamplerCreateInfo` of its own and pair it with whatever view it was
handed, so every target was read through a sampler that never saw the image. The fix is the rule
that a picture mixes nothing: `Executor::sampler_for` returns the sampler created with the image
behind a view, and `show()` uses it, inventing one only for a view this host never made. Field-wise
the two samplers were the same (`LINEAR`/`CLAMP_TO_EDGE`, mip 0), which is why this cost a day: the
difference is not in the struct, and comparing the structs is not the test. **The test is binding
the image's own sampler.**

**The title's own frame still does not reach the surface, and now for a stated reason.** With the
spike off (`SPIKE=0 sh run-window.sh 30`), the frame's drain is empty every frame
(`entries=0 lists=0 draws=0 why=empty`), the display pass logs `title=false overlay=true` — so what
is on screen is this host's own overlay fill, a uniform `(225,145,217)` — and the title's commands
are refused at their first bind: `a command this host did not run slot=50 why=no render target this
host can bind`, five times, once per state that tried. Nothing in the run reaches a draw, so there
is no frame of the title's to show. The next piece of work is therefore architectural, not a
diagnostic: the host has to bind the title's own render-target resources (create host images for
them and treat them as targets) before any of the title's lists can record a draw. That is the
`slot=50` wall, and it is the same wall checkpoint 2 went around by baking a probe list instead.

**Cold start: how to see each of these again.** `sh run-window.sh <seconds>` in
`~/.capy/work/xbox-shaders` with `RUN=<name>`; `SPIKE=0` skips the spike, `PROBE=0` keeps the
title's view, `EXTRA=VICTORY_QUAD_PROBE=<mode>` passes any other switch (`1`, `invert`, `overlay`,
`knownview`). The harness pushes the two baked modules and `vs_boot.dxbc`, taps Play at (720,787),
captures by pid, pulls the dumps, and restores `loader.env` + `launcher.properties` byte-identical,
verifying md5 on the phone after every pass — last verified `window34`, `b5baf1db…` / `0f94a8fa…`.

**Two traps this session paid for, both still true.** `SURFACE=swap` makes the swap chain extent
differ from the window, so `draw()` rebuilds the swap chain every frame (1,308 overlay creations in
25 s) — stable runs only. And the pulled `$RUN-surface.rgba` can be the *previous* run's file when
the app never got far enough to write a new one: `window30` and `window33` are byte-identical to
`window29` for exactly that reason. The capture (`$RUN-12s.png`) and the app's own
`what the surface holds` line are the evidence; the pulled file is a convenience that has to be
md5-checked for freshness before it is believed.

**One environment note that cost two void runs.** The phone's screen was owned by
`io.japp.blackscreen`, a black-screen clock app, so our launcher drew a single frame, lost focus, and
the harness's Play tap landed on the clock: both runs logged zero `victory :` lines and nothing in
them is evidence. `adb shell dumpsys window | grep mCurrentFocus` before a run tells you in one line
whether the phone is showing the title's launcher; `am force-stop io.japp.blackscreen` then
`am start -W -n com.victory.android/.LauncherActivity` recovers it.

### Current stop, 2026-12-04 05:20Z (XBOX-10 — superseded by the block above)

**The triangle is drawn into the storage buffer's window and read back — both checkpoints stand — and
the surface now carries a frame this host drew. It does not yet carry the triangle, and the reason is
one image, not a path: `textureSample` of the executor's target returns exactly zero.**

**The y convention is fixed, and it was naga's flip, not the title's.** `naga`'s
`spv::Options::default()` sets `WriterFlags::ADJUST_COORDINATE_SPACE` ("Flip Y coordinate of
`BuiltIn::Position` output", `naga-30.0.2/src/back/spv/mod.rs:1005` and `:1124`), which our stand-ins
and host quads used; the translated console modules never flip (the baked vertex module's epilogue is
`%out_pos = (v1, v2, v3, v0)` = the buffer's x, y, z and w = 1.0, and `rdna2spirv.py`'s `export()`
maps the four source registers through untouched). One flip now lives at the viewport
(`frame.rs`, `y = height`, `height = -height`, negative height being core in Vulkan 1.1) and every
module this host assembles clears `ADJUST_COORDINATE_SPACE` (`standin.rs`, `shader.rs`). Proof on the
device: the four-attempt control (probe, title, probe, title) gives **identical** readbacks for the
two programs (256 of 256 rows), and the title's picture is the exact mirror of what it was before the
flip — y = +0.8 now lands at the top, which is D3D's convention.

**The surface path works.** With `VICTORY_SHADER_SPIKE` off, the capture is the host's own frame.
With the probe's fragment stage painting four quadrants, the capture is those four colours filling
3120×1440 (`(0,0,204)`, `(255,0,51)`, `(0,255,51)`, `(255,255,51)`). Same swap chain, same render
pass, same pipeline, same present. So the capture, the compositor and the window are all fine, and
"the screen is black" was never a surface problem.

**What is broken: sampling the executor's target returns zero.** In one place, with numbers:

| what the title quad samples | on the surface |
| --- | --- |
| a constant colour (`VICTORY_QUAD_PROBE=1`) | four quadrants, fills the screen |
| the same sample **inverted**, `1 − rgb` | pure white `(255,255,255)` everywhere — so the sample is exactly 0 |
| this host's own uploaded tiles (`VICTORY_QUAD_PROBE=overlay`) | the tiles, coloured and varied |
| the executor's 256×256 target | black |

The descriptor writes are right and are logged (`bindings=[(0, SampledImage), (1, Sampler)]`), and the
target's tracked layout at sample time is `SHADER_READ_ONLY_OPTIMAL`, which is what the descriptor
declares. So the descriptor path, the sampler and the layout all behave for a host-uploaded image and
not for the executor's target: **the target image is the thing that cannot be read.**

**Next two experiments, in order, each one run.** (1) Sample the target's view with the *uploaded*
image's sampler (`Image::upload` builds its own; `show()` builds another) — if the triangle appears,
the difference is a sampler field, and the two `VkSamplerCreateInfo`s are then the whole bug. (2) If
not, compare the two images' creation parameters line by line (`Image::target` in
`crates/victory-gpu/src/vulkan/image.rs:115` versus `Image::upload`), starting with `sharing_mode`,
`initial_layout` and the view's subresource range, and add a `vkCmdPipelineBarrier` in the display
command buffer that transitions the target from the tracked layout to `SHADER_READ_ONLY_OPTIMAL`
immediately before the quad, which also tells us whether the tracking is honest.

**Two instrument traps this session paid for, both now fixed.** `SURFACE=swap` makes the swap chain
extent differ from the window, so `draw()` rebuilds the swap chain *every frame* (1,308 overlay
creations in a 25 s run) — stable runs only, and `resized` is the tell. And a `VICTORY_SURFACE_PROBE`
that suppresses the title's view makes a run say nothing about the quad; the switches are separate
now (`PROBE=0` shows the view, `SPIKE=0` skips the spike, `EXTRA=` passes any other variable).

**Harness state.** `run-window.sh` writes `VICTORY_SHADER_TRACE=1` always, plus
`VICTORY_SURFACE_DUMP` (the presented swap chain image, read back after present, which is how the
triangle was seen in the buffer at all), `VICTORY_SPIKE_DUMP` (each attempt's target), and — with
`SPIKE=0` — nothing else. It restores `loader.env` and `launcher.properties` byte-identical and
verifies md5 on the device after every pass; last verified run: `window29`, both at
`b5baf1db247b1d3cd45c1380f95b7128` / `0f94a8fac7cdf90964ef2a75168fee6f`.

### Current stop, 2026-12-04 04:10Z (XBOX-3 — superseded by the block above)

**The memory model works on this phone, and the title's own vertex shader draws a triangle from
it.** Both checkpoints, in order, on the device, with the numbers below. Build
`20261204T040640Z` (the gate's stamp), run pid 19854, log
`C:/Users/felix/.capy/work/xbox-shaders/window11.log` (isolate with
`awk '$3==<pid>'`; `logcat -c` does not clear this device).

**What changed, and where.** The translator (`I:/tmp/x3isa/leonida/tools/rdna2spirv.py`, patched in
place; pristine copy `leonida-vendor`, reproducible diff
`C:/Users/felix/.capy/work/xbox-shaders/window-ssbo.diff`) now gives `host_addr()` a storage-buffer
offset as its return value: `%heap_base` (push-constant dwords 8..9, the console's root constants)
plus the console VA, `>>2`, then `OpAccessChain %_ptr_SB_uint %window %c0 %idx` into one binding at
set 0, binding 31 (`std430`, `ArrayStride 4`, 64 KiB). All 19 `OpConvertUToPtr` sites were replaced
(`buffer_load`, `buffer_load_sub`, the four atomic sites, `mtbuf`, `global_byte_ptr`,
`global_sub` load/store, the typed-store merges, SMEM descriptor loads, BVH loads, the mesh-compute
epilogue). The emitted module declares `Int64` only: no `PhysicalStorageBufferAddresses`, no
`SPV_KHR_physical_storage_buffer`, `OpMemoryModel Logical GLSL450`, zero `PhysicalStorageBuffer`
references. That is what makes it runnable on an Adreno with `bufferDeviceAddress` absent.

**Checkpoint 1 (proved twice).** `the title's pipeline state is ready state=0x…` with the device's
own words beside it: `the device has no physical storage buffers … offered=false extension=true`.
The spike's pipeline reaches `vkCreateGraphicsPipelines` and succeeds.

**Checkpoint 2 (proved, with a picture).** In one run, three attempts into the same 256×256 RGBA8
target, each clearing first:

| attempt | vertex stage | result |
| --- | --- | --- |
| 1 | the baked title module, `key=dfafaf38…` (confirmed: `this state's own program came from the bake`) | `draws=1 black=43338 dominant=#40d973` — 22,198 pixels, 33.9% ✓ |
| 2 | this host's fullscreen stand-in | `black=0 dominant=#f2591a` — the whole target ✓ |
| 3 | a hand-written vertex stage that reads the same window (hardcoded base) | `draws=1 black=43338 dominant=#40d973` — the same triangle ✓ |

The window is at console VA `0x100`: the control word `stream(3,12,24)` = `0x00000C63` at `0x100`,
`stream(4,16,72)` at `0x10C`, positions (−0.85,−0.8,0) (0.85,−0.8,0) (0,0.8,0) at `0x118`, colours at
`0x148`, `user_data[8] = 0x100`, `window_offset = 0`. The readback of the target the title's shader
drew is `window11-0.rgba` (and `.png`): 22,198 pixels of `#40d973` on black, bounding box
x 20..235, y 26..228, base width 216 px at the top row, 110 px at NDC y=0 — the geometry of that
triangle to the pixel.

**The black frame was host-side, and it was one dword.** `crates/victory-gpu/src/vulkan/reflect.rs`
read `OpMemberDecorate`'s decoration out of the *member-index* operand instead of the decoration
operand, so the member-offset scan only ever matched member 35: the console's push-constant block
came out as its 32-dword array alone and the host pushed **128 bytes of 144**. The module's own block
is `%UserData` = array<32×u32> at offset 0 plus four dwords at 128/132/136/140, and a pipeline
layout that declares 128 for a module that declares 144 is a mismatch the driver resolves however it
likes — what Adreno did was feed the shader nothing usable, so `%heap_base` arrived as garbage and
every address the vertex shader formed missed. With `operands[2]` instead of `operands[1]` the block
is 144, the push is 144 (`the console's push-constant block declared=144 pushed=144`), and the same
module draws. **Refuted on the way:** the translation's own control flow, the window contents and
the access-chain arithmetic. Measured directly on the device rather than argued: a dump program read
the window's control word back as `#630c00` (`0x00000C63`) and vertex 0's x as `#9a9959` (−0.85f) —
the exact bytes the host wrote.

**What is still open, and not claimed.** The on-screen capture of the run stays black even though
the readback has the triangle: `show()` reports success and the target keeps its pixels, so the
offscreen target does not reach the surface — the next thing to instrument, and separate from this
checkpoint. And of the two triangles in the file: the title's has its base at the top and the
hand-written reference's has its apex at the top, identical areas and x extents. Something negates y
on one side of that comparison (a D3D→Vulkan y-negate in the translation, or my reference's naive
copy); the viewport is positive-height (`frame.rs:889`), so the mechanism is not yet identified.
Neither affects the checkpoint: both shapes are the buffer's triangle, and the memory model is what
was under test.

**Artefacts, in `C:/Users/felix/.capy/work/xbox-shaders/`.** `window-ssbo.diff` (the translator patch,
540 lines, reproducible from the clean vendor copy), `run-window.sh` (push bake and container, write
`loader.env`, tap Play, capture by pid, restore `loader.env`/`launcher.properties` byte-identical and
verify md5 on the device), `patch_spike.py`, `spvscan.py`/`spvtail.py` (module inspection),
`window{5..10}*.log`, `window10-0.png` (the picture). The bake is
`I:/tmp/x3isa/bake-window/cache/*.spv` with `manifest.json`.

**Rules earned here.**

- **A number the host prints about itself is not evidence about the shader.** The push size looked
  right because the code "pushed the console's block"; it printed 128 only after I logged the size
  beside the value. Log the size you push, not the name of the thing.
- **A stand-in fallback hides the error that caused it.** naga cannot parse `var<push_constant>` at
  all in this version ("unknown address space"), and `build()` swallows the translate error when the
  container is stripped, so three pipelines silently drew the host's fullscreen triangle with a
  state-hashed hue. A colour that is not the one you asked for is the tell.
- **Do not run the harness twice at once.** A build that ran under my edits failed and its chained
  run overlapped the next one; both wrote `loader.env`, one restore check failed, and the device was
  left with the spike's switches in place until I restored from `loader.env.before-window9`
  (pristine: `b5baf1db247b1d3cd45c1380f95b7128`, `0f94a8fac7cdf90964ef2a75168fee6f`). One harness,
  one device, one run at a time.

### Current stop, 2026-12-04 03:05Z (XBOX-9 — superseded by the block above)

**The queue is fixed and the draws reach the host; they are refused because the render target
they name cannot be bound.** Build `20261204T025718Z`, run pid 24610, log `I:/tmp/run17.log`.

**1. The frame handoff now drains completely.** The wait was moved from the present (where it
stalled the title at its second frame, every time) to the command queue's idle answer, slot 16,
which the title asks once per frame and which is exactly "has my work run yet". Measured:
`lists=10,530 ran=10,529 waiting=5` at 37 fps — **100% of what the title offers now runs**, against
3.6% before. The wait is bounded at 50 ms and logged itself 14 times, so the bound is loud.
`VICTORY_PRESENT_PACE=0` disables it; with it off the title free-runs at ~8,000 presents/s again
and is unstable (one of two unpaced samples hung at its second frame, both paced samples ran), so
**pacing is now the supported mode, not an experiment.**

**2. The bake is proved at pipeline creation: 5,894 translations came from it** in the run before
this one, with 4,256 misses and no stand-ins. The containers the frame binds are the title's
*embedded* shaders, not archive ones — `dfafaf38…` is blake3 of `prog-vertex.bin` (992 B),
`06295fb1…` of `prog-pixel.bin` (964 B), and neither is among the 26,503 containers carved from
`shaders.rpf`. Corpus coverage is a separate question from the first picture.

**3. The stop is now one counter deep.** With the queue drained, a frame records `draws=0`,
`drew=0`, `unpiped=3..5`, `unstated=0..1`, `targets=1`, and the first skip reasons name it:
`slot=50 why=no render target this host can bind` (6 of 16), `slot=50 why=target 0xa80004007ec000
unrecorded` (2), plus `slot=25 why=state … unrecorded`. Slot 50 is `OMSetRenderTargets`, so **the
title binds render targets that are not in the host's resource table**, and a list with no bindable
target runs no draws. The title does record draws — its own recorder histogram puts slot 12 at
375–563 of every 3,000 recorded commands (12–19%) — so this is a resource-reporting gap, not a
title that never drew. `bake hits: 0` in the paced run says no console pipeline has been built yet
in this phase, which is consistent: the draws never get far enough to need one.

**4. On screen:** flat. `#e794d9` twelve seconds after Play, flat black later; no geometry. With
`draws=0` that is what should be there.

**5. The real stop, found after the card above was written: this device has no physical storage
buffers, and the baked console shaders need them.** The vertex module the bake emits declares
`OpCapability PhysicalStorageBufferAddresses` (5347) and an `OpMemoryModel` of
`PhysicalStorageBuffer64` (5348) — it addresses memory through device addresses, which is how
Leonida's translator targets desktop GPUs. Our host enabled only `shaderDrawParameters`; with the
feature enabled (`create_device`, queried first, guarded, with a warning naming which half is
missing) the device itself answers: **`offered=false, extension=true`** — `VK_KHR_buffer_device_address`
is advertised but `bufferDeviceAddress` is not offered. So `vkCreateGraphicsPipelines` refuses the
module with "An unknown error has occurred, due to an implementation or application bug" — not a
validation message, because it is not a validation error — and every draw binding such a state is
`unpiped`. That is why 5,894 translations could be produced, consumed, and still paint nothing.
The pixel module is clean (no BDA; `Shader`, `ImageMipmap`, `OriginUpperLeft` only); it is the
vertex stage that carries the address mode.

**BDA is definitively absent: `extension_struct=false core_1_2_struct=false extension=true`** (build
`20261204T030926Z`, both the extension and the core-1.2 struct queried, the extension advertised and
the feature not offered). The fork is real.

**The change is bounded by a single choke point.** Every memory access the translator emits is
`OpConvertUToPtr %_ptr_PSB_arr (heap_base + xbox_va)`: the console's GPU address window is mapped
into **one host buffer**, its device address arrives as push-constant dwords 32..33 (`%heap_base`,
built once in the entry block), and `host_addr()` (`rdna2spirv.py:1529`) is the only function that
forms the address — 20 call sites, 20 `OpConvertUToPtr`, 42 `_ptr_PSB` type uses, all downstream of
it. So the provenance a post-pass would have to recover is written out literally in the code, and at
translation time it is a single function returning an integer. Replacing that function's contract
with "return an offset into a storage-buffer binding" is a mechanical change at one place rather
than an addressing mode threaded through the translator.

**The spike, and its acceptance test, are: one SSBO binding holding the guest's GPU address window,
`host_addr()` returning an offset, one 35-instruction vertex shader from our own blob, and a
pipeline on this device that draws a triangle whose vertices come from that buffer.** Not the
title's frame — a triangle. If that does not work, the title's frame will not either.

**Next move, superseded by the above:** the translation has to avoid physical storage
buffers before this phone can run it — either a Leonida-side switch/mode that emits descriptor-set
storage buffers with offset arithmetic (no such option exists today: `--help` has wave64, bary,
texel-offset, mesh-compute and FMA fallbacks, nothing for addressing), or a post-pass over the
emitted SPIR-V that rewrites physical-buffer pointers to buffer+offset. Confirm first with
`VkPhysicalDeviceVulkan12Features` before declaring BDA absent — that query has not been made.

**Next move (superseded by 5):** find why the RTV handles the title binds are absent from `resources()` — the loader's
`on_resource` reporting of RTV/DSV views (and whatever `0xa80004007ec000` is) — not the shader path.

**Rules earned tonight, not notes.**

- **`adb logcat -c` does not clear this device's buffer.** A capture right after `-c` still held 57
  lines, and a "fresh" `trace4.log` matched the previous run exactly (435,115 lines, same pid 4709).
  **Every run is isolated by pid**: `awk '$3==<pid>' trace.log > run.log`. Never trust the clear.
- **A control that silently does not take is worse than no control.** The `VICTORY_PRESENT_PACE`
  switch was cited as evidence in a bisect before it was verified; it has now been verified in both
  directions on the same build. Verify the control before believing the result.
- **A bisect by removal of the whole change beats a bisect by flag.** Removing the wait entirely ran
  the title; disabling it with a flag did not. That is what exposed the flag as untested.

### Current stop, 2026-12-03 08:25Z (XBOX-9)

**The container is a registry with a per-frame view, not a work queue.** It is built once at
boot, its constructor populates it with a **static registration table**, and every tick it
rebuilds a filtered view of that table for a per-frame collector. The 115 entries are not
jobs and were never meant to be drained.

**1. Creation is the enrolment, and the constructor does the populating.** The record factory
`0x258D750` is the only writer of the record array: `cmp eax,[rbx+0x3C]` against cap
`[rbx+0x38]` at `0x258D857`, growth `count + max(1, count/2)` (`0x258D85C..0x258D8B0`), store
`[r15 + count*8] = rdi` at `0x258D8CA`, `[rbx+0x3C] = count+1` at `0x258D8C2`. So the layout is
**cap `+0x38`, count `+0x3C`, pointer `+0x40`**, and the same shape the walk uses
(`mov r8,[rsi+0x40]` at `0x146DFA`, bound `[rsi+0x3C]`).
The owner is not an argument: the dispatcher `0x1C86590` reads `[[gs:0x58]+0x128]` through
`0x12EC210` at `0x1C865A8` and passes it as rcx to the factory at `0x1C865C7`.
The container factory `0x5BF0B10` allocates 0x638, runs the constructor `0x1DECCB0`, stores the
global `0x9844898`, then tail-jumps to `0x1DECC30`, which calls the registration table
`0x5B41260`: **296 calls**, overwhelmingly leaves that build a four-qword descriptor
`{&flag, cbA, cbB, cbC}` and call the dispatcher with a literal event hash (`0x5B416E0` hash
`0xdee174be`, `0x5B41730` hash `0xfa8f43c2`, ...). The dispatcher turns each into a record. Measured, build
`20261203T082309Z`, run 201, creation trap at `0x21B8A5D`: the registry already reads
**cap 0x13C / count 0xF9 (249)** in all three arrays — 249 registrations exist by the time the
factory returns, because the table runs inside it.

**2. The tick rebuilds the view; the submit hands it over.** Base tick `0x1423B0` → `0x1423F0`
calls `0x143120` (clear: `[this+0x90]=0`, reset each record's `+0xC9`, free the child array,
zero `+0x98/+0xBC/+0xA0..+0xC0`), then `0x143BB0` (rebuild from `[this+0x3C]/[this+0x40]`
into `[this+0x88]`, u16 count `+0x90`, cap `+0x92`), then vtable slot 6. The submit
`0x509B3E0` pushes `[rsi+0x88]` × `word [rsi+0x90]` through `0x509B890` (per-record filters on
`+0xE0/+0xE1/+0xE2/+0xE4/+0xE8/+0xF7`) into `0x560B0`, whose consumer `0x4E53470` dedups by
`+0xCE` in the bitmap `[view+0x1870]`, keeps min/max/count at `[view+0x1A90..0x1A94]`, unions
the mask `0x3F470` from the 0x220-stride table `[view+0x1AA0]` into `[view+0x1630]`, and
releases dependents via `0x4E546D0` over children `[rec+0x90]`/`[rec+0x98]`. **The consumer is
the container's per-frame collector, not a job body.** Measured, same pass, 60 s after map:
`+0x88 = 0x65eee29200, +0x90 = 115, +0x92 = 128`, and the first three entries read
`owner = container, index 0/1/2, +0xF4 = 3, +0xF8 = 0, +0xDC = 0xdee174be / 0xfa8f43c2 /
0xb98e8778` — exactly the first three hashes of the registration table. The view is the
registry, filtered. At creation the view is empty (count 0, cap 0, pointer uninitialised,
because the constructor only zeroes `+0x08..+0x47`).

**3. Why the walk `0x146DE0` never sees them — and it never should.** Only this record class
can be in `[owner+0x40]`, and the walk iterates exactly that. But the walk is the **ctx**
class's override of vtable slot 14: its address appears once in `.rdata`, at `0x6186860` =
ctx vtable `0x61867F0` + 0x70, and it tail-jumps to the base `0x144140` at `0x1470D1`. The
container's own vtable `0x6186300` slot 14 **is** the base `0x144140`. Both classes call the
same base constructor `0x1C8F8B0` with different name hashes (ctx `0xA6D1346C`, container
`0xAC407EB2`): siblings, not one instance. The 249 were enrolled in the container's registry;
the walk belongs to the ctx's registry. There is no edge from the container to the ctx, so
"were they meant to be in it" answers itself: no — the container's per-frame consumer is
`0x4E53470`, reached by the submit, not by the walk.

**4. `+0xF4` is a flags byte, not a monotone 3 → 0 state.** The factory sets 3
(`0x258D847`). The walk clears bit 0 only (`3 → 2`, `0x1470AA`/`0x1470B4`, and only when ≥3);
`0x1448DD6` ORs bit 1; `0x1445CD0` toggles bit 2 from `[rdi+0x62A0]`; `0x1445D6E` masks
`0xE1`; and the completion at **`0x149F59` writes a literal 0** on the finished record
(`mov rax,[r12+0x40]; mov rax,[rax+rbp*8]; mov byte [rax+0xF4],0`, `rbp = [r12+0x3C]-1`) and
then dispatches a follow-up event (hash `0x12C8A67A`). The three consumers that wait for 0 are
waiting for that completion, not for a demotion. XBOX-8's "no record-class site writes 0" was
a class-constrained-scan artefact: the completion writer sits outside the class it scanned.
(The `+0xF4 = 3` reading itself stands — measured on all 115 view entries in both passes.)

**5. Exactly one submit is statically reachable, and it is the boot one.** Of the 141 distinct
functions that reference the container global `0x9844898`, exactly one calls a submit: the boot
init `0x21B8960` at `0x21B8A64`, through the wrapper `0x21B8B20`. All 17 submit entry points in
the image are named and classified in `reports/XBOX-9.md` (12 direct calls, 5 shared/tail-jump
stubs; every chain ends at a function with zero direct callers — init tables, vtables, threads,
computed jumps). Device, run 201: **the boot submit trap at `0x21B8B20` never fired.** The
creation trap did fire, so the mechanism works; this pass simply never submitted. The view was
nevertheless built (115 entries at 60 s), so the tick path runs before and without the submit.

**6. The open question, stated exactly.** The view is rebuilt from the registry every tick and
the only submit found is the one-shot at boot. Whether the missing per-frame submit is **a call
this bring-up never reaches** or **a warm-up that fires only in a state these passes do not
reach** is the day-shift question. Nothing in the image produces a per-frame submit on any path
we can walk; that is a wiring question one level above any single byte, and a positive answer
to either branch needs a breakpoint on `0x509B3E0` with a pass that gets past the black screen.

**Shim surface:** none in this reading. Nothing here asks for a kernel or GPU change; the title
stops before the collector's consumer does any work, and the collector is entered only via a
submit we cannot make fire.

### Previous stop, 2026-12-03 08:05Z (XBOX-8 — superseded by XBOX-9 above; its readings are overturned, its measurements stand)

> **Overturned by XBOX-9 (2026-12-03 08:25Z), kept as recorded:**
> (a) "115 scheduler records ... work queue" — the 115 are a **per-frame view** of a
> 249-record static registration registry that was populated inside the container's own
> constructor (`0x5B41260` → `0x1C86590` → `0x258D750`); they are not jobs and nothing drains
> them.
> (b) "No record-class site writes a literal 0" — false. The completion `0x149F59` writes
> `byte [rec+0xF4], 0` on the finished record. The class-constrained scan missed it.
> (c) "The records are never enrolled in the per-frame walk" — true but misdiagnosed: the walk
> `0x146DE0` belongs to the **ctx** class (vtable `0x61867F0` slot 14), not the container
> (vtable `0x6186300` slot 14 = base `0x144140`). Enrolment was never the missing step.
> The measurements below (submit runs once, pushes 115, drains 115, all read `+0xF4 = 3`, no
> `3 → 2` demotion) all reproduce.

**The shape, measured end to end.** The title builds 115 scheduler records, submits them
**once** from the one-time bootstrap, pushes **all 115** into the submit's own stack-local
ring, the flush drains **all 115**, and the drain discards **every one** at a per-record gate.
One to three frame updates then run, the renderer's own drain stays empty, and the title sits
there. Nothing is lost, nothing is missing, and no thread is deadlocked.

**1. The solid finding: `record+0xF4`.** The record factory `0x258D750` stamps
`mov byte [rdi+0xF4], 3` at `0x258D847`. The ring walk's per-record gate is
`0x4E53610 cmp byte [r12+0xF4], 0 / je work`; the work path is `0x4E536B2` → `0x3F470` +
`0x4E546D0`. A record with `+0xF4 != 0` is skipped with no call at all.
- Measured, build `20261203T075501Z`, runs 71 and 72, **with the submit verified present
  first in both** (`submit 1`, `push 115`):
  `f4 gate hits 115 last 0x3 not3 0 | f4 demote hits 0`, identical in both passes.
  **Every one of the 115 records reads 3, and the `3 → 2` demotion never fires.**
- So the records are **never enrolled in the per-frame walk** `0x146DE0`, the sequence that
  would take them from 3 to 0 never starts, and the drain waits forever for a 0 that nothing
  produces. That is a wiring question one level above the byte.
- Static, class-constrained (no raw displacement scan): the record class's writers are the
  factory's `= 3`, four sites that **copy** the byte from a register (`0x109F637`,
  `0x16C0E79`, `0x5262559`, `0x5475964`), and the single `3 → 2` demotion at
  `0x1470AA`/`0x1470B4`. **No record-class site writes a literal 0**, while three
  record-class consumers wait for exactly 0 (`0x4E539B8` in the completion, `0x4E5471E` in
  `0x4E546D0`, and the ring gate `0x4E53610`).
- Reproduced in six passes across four builds and both title states: `push 115`, `ring 0x73`,
  `drain 115`, `per-record 0` (runs 42, 52, 61, 62, 63, 64).

**2. The instrument rule, and it cost most of a night to learn.** This title's timing is
sensitive enough that a diagnostic printing on a hot path changes what it does. Six passes
with a readout that printed ~30 lines every 5000 d3d12 dispatches: **1 of 6 submitted**. Four
passes with a single line written once at 60 s from a sleeping thread: **4 of 4 submitted**.
Instruments write once, off the hot path, or the numbers describe the instrument.
(`GDK_ONE_LINE`, `run33.sh` `ONELINE=1`.)

**3. The open question, and it is one pass.** The 0 that three record-class consumers wait for
is produced by nothing in the image. Either it comes from **the platform surface we
implement** — the contract we owe the title, which would make this a design task — or the ring
gate's polarity is not "ready when zero" for this record flavour and we are reading it
backwards. Both are answerable cold tomorrow; `+0xF4 = 3` on all 115 with no demotion is the
fact to start from.

**4. Retired tonight, each by measurement.**
- The completion-in-queue-C deadlock: `0x548C0` (queue C's push, `[0x764A8F0]`, 292 call
  sites) ran **0** times, and 0 of those from the submit's return `0x5098AFD`; the
  registration `0x5098A70` never ran, so nothing was ever enqueued. Consumer `0x256FA70` 0,
  task-object build `0x55AD84D` 0.
- "The submit never runs again": the submit runs once and pushes everything; the earlier
  reading that 111 records were never pushed came from `+0xF0`, which is not the submission
  state field it was taken for.
- "The park at `0x509B6F6`": `+0x48 = 1` is the single submit's own unpaired `lock inc` at
  `0x509B420`; with one submit there is no waiter, so that gate is armed and never entered.
- "The harness loses the logcat tag": `run31.sh`/`run32.sh` wrote to a hard-coded
  `run30.log`. **Correction to XBOX-7 §24/§26: the synthetic-pacing negative is stronger than
  recorded, not weaker** — that file holds `SYNTHETIC pacing probe 1` and `2`, so the probe
  executed.

**5. If the day shift picks this up.** Build with `sh I:/victory-build/build_app.sh`; run with
`RUN=<n> ONELINE=1 PROBE=1 sh ~/.capy/work/xbox8/run33.sh 75`; the harness writes its own
log, gates on `hle:` lines (exit 5 = discard the pass), restores `loader.env` and
`launcher.properties` byte-identical, and the counters arrive on **one** log line each.
**Always check `submit` reads 1 before interpreting any counter** — a pass that reads 0 is the
instrument talking. Diagnostics live behind `GDK_COUNT_QUEUEC`, `GDK_COUNT_SUBMIT`,
`GDK_COUNT_CALLERS`, `GDK_PROBE_F4` and `GDK_ONE_LINE`, all inert without their variable.

**6. Artifacts.** Full write-up `reports/XBOX-8.md` on the captain drive (§4 push/drain, §6
the noisy distribution, §7 the writer search, §8 the quiet-instrument result). Pre-edit loader
at `~/.capy/work/xbox8/loader.pre-queuecount.cpp`. Logs `run33`-`run42`, `run51`-`run56`,
`run61`-`run64`, `run71`-`run72`.

### Current stop, 2026-12-03 03:10 (hand-written; superseded — read the XBOX-9 block first)

> **Superseded by XBOX-9 (2026-12-03 08:25Z).** The whole pool-gate reading below is retired:
> `container+0x5A0` is not a park the submit must open, and the "link list at `+0x0C`/`+0x10`"
> is not a job queue. `+0x48 = 1` is the single submit's own unpaired `lock inc` at
> `0x509B420` (XBOX-8 §4). What survives: the predicate slot `[vtable+0x58]` is the base stub
> `0x503F490`, and the in-flight marker is `+0x608` on the embedded record at `+0x600`.

- **Where the title stops:** the main thread `[00]` waits on the gate at `container+0x5A0`
  (rva `0x258DB70`), and the submit driver `0x509B3E0` cannot reach the code that would
  open it: the container's link list at `+0x0C`/`+0x10` is empty, so no job is queued, so
  the completion is never produced (section 24).
- **The address and call counts:** build `20261203T030154Z`; park row `slot 0x65E4411BA0
  container 0x65E4411600 +0x0C 0 +0x90 8388723`; 25 references to the container and 1 to the
  slot in 286,724,096 bytes; driver `0x509B3E0` is 251 instructions, `0x509B3E0..0x509B88B`.
- **What changed:** the predicate slot `[vtable+0x58]` is the base stub `0x503F490`
  (`xor eax,eax; ret`), so the driver writes the gate `+0x70 = 0`; and the in-flight marker
  is `+0x608` on the embedded record at `+0x600`, not the bit in `+0x90`.
- **Still unverified:** the filter's verdict on the 115 live entries at `[+0x88]`, and
  whether any `[+0x40]` table entry equals `container+0x5A0`. One loader print, one run.

### Run 5 (2026-12-03, three runs through the launcher): both booleans answer false, and the black screen is explained

Build `20261203T000306Z`, installed over the previous APK with the title kept. `am start`
of `.GameActivity` is refused (`Permission Denial: ... not exported from uid 10261`), so every
run goes `LauncherActivity` -> tap **Play**, with `overlay.enabled=false` and
`hud.enabled=false` written to `files/victory/launcher.properties` for the duration and
restored afterwards (the file's pre-run bytes are kept at `I:/tmp/launcher.properties.before`,
sha256 `59d2976d...`).

The startup line fired once per run:

```
loader: run as Xbox Series X (13824 MiB title memory), content -- remote stream -- local (none), remote 127.0.0.1:7002
```

`GDK_CONSOLE` is unset, so Series X is the default, and the line names the content source
that produced the log. Both lying booleans now answer honestly:

- slot 4 (`QueryApiImpl`, the runtime configuration): `slot 4 capability predicate -> false`
  twice, then `slot 4 answered with the configuration "CERT.DEBUG"`. The `unimplemented`
  hits on slot 4 belong to the other interfaces.
- slot 25: **four** lines, `QueryApiImpl slot 25 capability predicate (145f41040) -> false: no
  method of that interface is implemented`. An earlier reading of the same log said slot 25
  was never asked; that was a `head`-truncated grep. It is asked, and it now answers false.
  The `slot 25 (+0xc8)` first-hit lines at `0x140344188` and `0x1400327bc` are `d3d12.Device`
  and `d3d12.CommandList`, a different interface answered by the graphics dispatcher.

`grep -ic abcd238` is **0** in all three runs: `0xABCD238` is still never written. The park is
unchanged and still twice per run -- `the guest faulted; parking this thread so the host keeps
its frame`, with `the guest block being executed is rva 0x585f3f0` and `at the fault rip is
image rva 0x585f3f0; rdx is null` -- and the futex probe shows the container's vtable,
`delegate+0x80 0x65e51f17b0 [delegate] 0x146186300 (rva 0x6186300)`, with
`fn+0x50 0x1421b8f00 (rva 0x21b8f00)`, exactly as section 18 predicts.

**The title presents four times and then not again.** `the title presented` appears 4x per run
(that line fires for `count <= 4` and every 60th), while the host's own heartbeat reads
`presenting frames=3333 fps=60.5`. After the fourth frame the host repeats it. That frame has
nothing in it:

```
victory_gpu::vulkan::frame: the frame's batch is submitting entries=0 lists=0 draws=0 targets=0 recorded=false   (33x)
victory_gpu::vulkan::frame: the title's pipeline state could not be built state=0x75d0ff0000 error=translating the vertex stage: parsing the DXIL container: the container did not parse (code -4)   (4x)
```

**And the display really is black.** Three `screencap`s taken during the run are byte-identical
(`127f2f02...`, mean 0.2/255, 0.17% of pixels above 8) while the home screen captured the same
way is 91.9% above 8 at 1440x3120. The window is not the problem:
`Window{87f6ade u0 com.victory.android/com.victory.android.GameActivity}` is
`isOnScreen=true mViewVisibility=0x0 mObscured=false`, `fl=0x81810500 pfl=100008c0` (no
`FLAG_SECURE`, 0x2000), and SurfaceFlinger lists the layer
`87f6ade com.victory.android/com.victory.android.GameActivity#29707`.

So "the title presents at 60 fps" is not evidence that anything reached the screen: the title
presented four empty frames and the host has been repeating the fourth since the park. Two
gates stand behind that, and neither is proven downstream of the other yet: the park (who
queues work into `[this+0xc]`/`[this+0x90]`, section 18) and the DXIL container that fails to
parse before any list is recorded (`recorded=false`, so even the `#3cf23c` stand-in state is
never reached through a recorded list).

### Run 6 (2026-12-03 00:37): the description walk is the shader stop, and the park object is not the container

One run, three instruments, build `20261203T003157Z`: the stage dump (`GDK_DUMP_STAGE=all`),
the description header beside the offsets this host reads, and a park-time read of the
container's fields. `loader.env` carried `GDK_CALLCOUNT=8`, `GDK_FUTEX_PROBE=1` and the dump
switch for the run and was restored to its two lines afterwards (34 bytes, LF).

**The shader stop is ours, and it is a length test.** The two states and their descriptions:

```
key=0x75b15a8000 bytes=584 streamed=true  word0=0x00000000 root=0x0
  vertex=0x14688e13c+992  pixel=0x14688fc6f+964      <- DXBC envelopes, NOBC, stand-in drawn
key=0x75c6481000 bytes=584 streamed=false word0=0xd0e92000 root=0x75d0e92000
  vertex=0x65da786808+388 pixel=0x65da78698c+188     <- no container magic, refused
```

`stream_description()` is only called when the raw description's length is *not* `0x248`.
The first state arrived as 688 bytes and was converted; the second arrived as exactly 584
bytes and was taken for the canonical `D3D12_GRAPHICS_PIPELINE_STATE_DESC` without a walk.
Its dumped programs are not shader containers: 388 and 188 bytes, no `DXBC`, no `DXIL`, no
`BC C0 DE`, no `NOBC`, and the second contains the ASCII `POSITION` at +0x56 — they read as
signature/state structures, which is what a mis-walked description produces. So the -4 is
`dxil-spv` being handed something that is not a container, and the `stripped()` guard misses
it for the honest reason that it is not a stripped container either.

**The park object is not the shape section 18 predicted.** The park-time line reads, on the
object whose vtable is `0x6186300`:

```
at the park, container 0x65dd2f1600: hook+0x50 0x2a4 [not the closure's invoke], +0xc 0,
  +0x90 115, gate+0x5a0 0x0, count+0x68 0x0, map+0x628 0x4600000080 size+0x630 0x65de4ae6d0
```

`+0x50` holds a small integer rather than the closure's invoke `0x21C3B60`, `+0x90` is 115
rather than zero, and `+0x5a0` is null, so there is no gate to read a count from. Either the
object the futex probe reaches is a different instance of the same class than the one the
driver runs on, or the offsets in section 18 belong to a subobject that this object does not
share. Both are cheap to separate: the probe's own row already carries the object, so the
next run can print its neighbours and compare with the driver's `this`.

**What the run did not settle, and what changed after it.** The 584-byte blob is not a
subobject stream either: a stream starts with a tag, and this one's first word is a heap
pointer (`0xd0e92000`), so `greedy()` finds no walk and `stream_description()` would bail.
So the length test is not the whole bug: the state's description names signature-shaped
blobs as its two programs, and *that* is the stop. `frame.rs` now asks what the description
names instead of trusting its length — `sniff()` reads the `0x08`/`0x18` pairs and returns
`Containers`, `Half` or `Unnamed` — and it says so once per state, in words that name the
branch and the evidence (`a 584-byte description names no DXBC at 0x08 or 0x18, and its
first word is not a subobject tag: this host cannot walk it, and the shader stop is here
rather than in the translator`). Behaviour is unchanged for a state whose pairs do name
containers, which is why the stand-in path still draws.

The two dumped descriptions are fixtures in `crates/victory-gpu/testdata/` and three unit
tests run them through the rule (`description_fixtures`: containers, unnamed, and that the
two take opposite branches). `build_app.sh` now runs those three by name and
`testDebugUnitTest` before it packages, so both the JVM suite (24 tests) and the Rust guard
have to pass before an APK is stamped or installed. The crate's other tests are not in the
gate: three of them (`indirect::tests::*`, `watch::many_askers_tests::no_mapping_is_lost_*`)
fail intermittently under parallel load on this machine and pass alone.

**Run 7 (01:14), the capture log, and it corrects the table I first wrote from it.** Counted
properly, by which *function* printed the line:

| capture function | caller rva | captures | what arrives |
|---|---|---|---|
| slot 57, `CreatePipelineState` | `0x247757E` | 24,334 | 584-byte descriptions, shader slots `18c`, `184`, `1e8`, `1e0`, `1d0`, `1d8`, `1f0`, `1f8` |
| `pipeline_from_source` | `0x24800DB` | 2,656 | **`{size = 584, pointer}` streams** |
| `pipeline_from_source` | `0x2479A8D` | 14 | `{size = 688, pointer}` streams |

So the failing state is not a description at all: it arrives through `pipeline_from_source` as a
**584-byte stream**. The loader copies exactly the stream the title named — correct — and the
host then decides by length that 584 bytes must be the canonical description and walks it as
one. The 688-byte streams escape that because their length differs. That single ambiguity is
the shader stop: a stream of exactly the canonical size is silently taken for a description.

The fix belongs at the boundary where the fact already exists: the loader knows it was a
stream, and it should say so (a flag beside the bytes) instead of throwing the knowledge away
and letting the host guess from a length.

**The park object, with identity.** `the park's object 0x65daf632b0 vtable 0x146186300 (rva
0x6186300), 0x590..0x5b0 100010 10000000000000 0 65dafdfa00 400, probe object 0x65daf63850
vtable 0x0` — an instance of the container class, but with `+0x50 = 0x343`, `+0x90 = 115` and
`+0x5a0 = 0`. The next read compares it with the instance the factory publishes at
`0x9844898`; if they differ, the park is on a different instance and section 18's offsets were
never about this object.

**The fix the next session lands first: the kind byte.** The fact that a pipeline blob
arrived as a stream is known in `pipeline_from_source` (`Probe/loader.cpp`, the `streamed`
test on `{size, pointer}`) and is thrown away at `VictoryLoaderPipeline(state, bytes, size)`.
It has to cross the boundary:

1. `Probe/bridge.cpp` — append `void (*pipeline_kind)(void*, uint64_t, const uint8_t*, uint32_t,
   uint32_t)` to `VictoryLoaderHost` and add `VictoryLoaderPipelineKind`, which calls it when
   set and falls back to `GHost.pipeline` when not. Appending keeps both directions tolerant:
   an old host sees a null pointer and an old loader never calls the new one.
2. `Probe/loader.cpp` — call it with kind 2 at the stream site and kind 1 at slot 57's
   description site. `0x247757E` (24,334 calls) is already logged by the description-site
   capture line, so no extra instrumentation is needed there.
3. `apps/victory-android/src/bridge.rs` — store the kind beside the bytes (a parallel
   `HashMap<u64, u32>`, or a small struct in the value), and thread it through `render.rs`'s
   copied tables into the states map the frame builder reads.
4. `crates/victory-gpu/src/vulkan/frame.rs` — `build()` takes the kind; `Sniff::Containers`
   for a stream, or a stream for containers, logs one line naming the disagreement and says
   which signal won (the flag wins, the sniff is checked). Unknown kind falls back to the
   sniff, which is what runs today.

The fixtures in `crates/victory-gpu/testdata/` already hold a real description and a real
584-byte stream, so the guard for this change is in the gate before the change exists.

### Run 8 (2026-12-03, 01:30): the kind byte lands, and its premise does not survive the log

Build `20261203T012744Z`. The kind byte is in the ABI, the host decides from it, and
the gate is green (6 fixture tests, 24 JVM tests). The run then says the thing the
plan was written for does not exist: every 584-byte blob — 24,225 at slot 57 and
2,689 at `0x24800DB` — is a **description**, and the only streams are 14 of 688
bytes. The failing state `0x75d0fe8000` is named by the new line as
`kind=Description … walked=false`, so it took the same branch as before, and its two
programs are still the 388/188-byte non-containers. The park identity is answered:
`[0x9844898]` and the park's object are the same instance, so section 18 was reading
the driver's container and its offsets are what is wrong. Section 19 has the
evidence and the two other things the runs contradicted.

### The frame loop paces, and does not present (run280 onward)

**Correction, kept deliberately.** `run270` through `run277` reported that the
title presented, and the app logged `the title presented; this host draws the
frame` 95 times up to `presents=5460`. That was this loader's own doing. The
second argument of `d3d12.Device` slot 81 is not a frame buffer: in `run274`,
`run276`, `run277` and `run278` it is the exact address of the `d3d12.PacingHandle`
object created by device slot 80, on four separate runs. Slot 81 is the
frame-pacing wait, and wiring it to the host's present callback told the host a
frame had been shown when the title had asked about pacing. Nothing presents:
there is no swap chain and no present-shaped call anywhere in the log.

The handler now answers "paced, nothing to report" and never reaches the host's
present path. The log line reads `frame paced`, not `retired frame`.

**The contract.** From `0x2482710`, once per frame: `(this, pacing handle,
0x11100, &written, entries)`. The title re-reads the fourth argument as the number
of records written and walks that many `0x38`-byte records, each carrying a status
of `0x1000` or `0x10000`, a flag byte at `+8` and a handle at `+0x18`, then
dispatches on that status with `dl=9` or `dl=0xA`. Those are pacing-feedback codes
this runtime does not produce, so the handler writes **zero** records rather than
inventing them: a fabricated status would send the title down a path driven by a
value nobody produced.

Measured over `run280` and `run281`: **944,408** and **891,793** guest calls,
73 to 85 paged frames, stop unmoved at `0x20c483482078c08d`. The frame count is a
range because the loop is bound by wall clock or a semaphore race, not by a fixed
iteration count.

**`d3d12.CommandAllocator` slot 9 is a callback registration.** From `0x1884FE`:
`lea rdx,[14555DF10h]; mov r8,rsi; mov rcx,[r14]; call [rax+48h]` - `rcx` the
allocator, `rdx` the argument, `r8` the out slot. Rva `0x555DF10` is inside
`.text` (`0x1000..0x5F40966`, `code|execute|read`) by the PE section table, so the
argument is a pointer to code and not a description. The loader keeps the pointer,
calls nothing, returns success and leaves the out slot untouched; in `run278` and
`run279` the title never reads it back (no fault at the title's own site).

### The queue answered yes and nothing appeared (run284, run285)

The submit family was made to answer success with nothing recorded - slot 32
`(queue, count, arrayA, arrayB)`, slot 35 `(queue, 1, &table[index], buffer, 0)`
and slot 16 - the same move that cleared the pacing call at slot 81. Then two
runs.

**898,165** and **988,941** guest calls, both stopping at
`0x20c483482078c08d`, submits accepted about once per frame. The set of
`(module, slot)` pairs in `run285` is **identical** to the baseline in `run280`:
not one new call site, no swap chain, nothing present-shaped. `Resource` slot 8
is still reached, in the same shape.

So the title does not present when its queue stops saying no. Presentation is
behind the backend, and the stubs were reverted in `run286` (0 accepted lines,
4,884 `unimplemented`, same stop) because a submit that reports success with
nothing recorded is exactly the thing never to leave in the tree.

Also corrected here: slot 81 **is** called once per frame - paced lines track the
frame count in every run - so the earlier "one present per submit" was wrong in
its noun, not its arithmetic. It is one pacing call per submit.

### The gate is an early return, slot 9 does not replace it, and the stop is not a jump target

**The gate: `d3d12.Resource` slot 8** (`+0x40`), from `0x5121891`:
`call [rax+40h]` with `(resource, 0, &[rsp+30h], rsi)`, then the error reporter
`0x144E9B660`, then `test ebx,ebx; setns al; js 0x512172Ch`. `E_NOTIMPL` is
negative, so the branch is taken, and `0x512172C` is `add rsp,0x6F8h` and eight
pops (`pop rbx; pop rbp; pop rdi; pop rsi; pop r12; pop r13; pop r14; pop r15;
ret`) - an early return out of the per-frame function. That is why nothing drew.

**The record is the title's own layout, supplied by the title.** The struct at
`[rsp+30h]` is `0x6C8` bytes the title copies in itself at `0x5121808`, from its
cache at `0x1475E7798`, through a map-lookup-then-copy helper at `0x5121980`.
Base offset at `+0`, end at `+8`, stride at `+0x10` - which the title multiplies
itself (`imul r14,[r15+10h]`). So this is a commit, not a layout query, and the
earlier "row pitch = width x bytes per pixel, total = pitch x height" derivation
does not apply. The loader copies the record per resource and returns success,
with the log line `d3d12.Resource slot 8 took layout N for 0x..., M kept, no GPU
write`: there is state behind the success, and no GPU memory is written.

**Slot 8's success clears the early return and buys one new call site.**
`run287` and `run288`: **1,043,356** and **879,119** guest calls, at
`0x20c483482078c08d`. Slot 8 is accepted about once per frame, and the only new
`(module, slot)` pair against `run286` is `d3d12.Resource` slot 9 (`+0x48`) at
about once per frame. Still no command list, no clear record beyond the 12
start-up block copies, and nothing present-shaped.

**Slot 9's dispatch is a tail jump, and that is why the reported site looks
wrong.** The call at `0x20A8F4F` (`e8 8c 1c de 02`, `call 0x144E8ABE0`, read
from the raw bytes) reaches:

```
0x144E8ABE0  mov r8,rcx              ; the 0x40-byte record
0x144E8ABE3  mov rcx,[rcx+10h]       ; the object, out of the record
0x144E8ABE7  test rcx,rcx / jne 0x144E8ABED / ret at 0x144E8ABEC on null
0x144E8ABF1  movzx eax,word [rdx+10h]; r9d = eax & 1F80h; cmp r9w,980h
0x144E8AC3D  alt branch: edx = 0
0x144E8AC20  mov edx,[r8+38h]        ; argument 2
0x144E8AC24  mov rax,[r8+28h]; r8 += 20h; cmove r8,rax   ; argument 3, or null
0x144E8AC36  mov rax,[r9+48h]
0x144E8AC3A  jmp rax                 ; slot 9, a jmp and not a call
```

Because the dispatch is a `jmp`, **the caller's return address stays on the
stack** (`0x20A8F54`), so the call site the loader reports is correct and the
earlier "misattributed caller" was a misaligned decode: the region
`0x20A8F30`-`0x20A8F4E` does not decode as code at those offsets, and the only
valid boundary is the function start `0x20A8F20` (`56 57 48 83 ec 28`). That is
the second turn a misaligned read cost; decode from a proven boundary first.

**Slot 9's contract:** `(resource, dword at record+0x38, record+0x20 or null)`.
The caller discards the answer - `0x20A8F54` is `mov rax,[rsi+0E0h]` and the loop
at `0x20A8F62` continues - so unlike slot 8 this cannot gate the frame.
Implemented, in `run289` and `run291`: **1,047,798** and **976,856** guest calls,
both at `0x20c483482078c08d`, the same stop as `run288`. Every dispatch logged
`field 0x0, arg3 0x0`, i.e. the record's `+0x38` is zero and `+0x28` is zero so
the title itself asks for a null third argument. No new `(module, slot)` pair,
no command list, no present. `run290` is degenerate and counted as nothing:
**295,477** calls stopping at `0x6961dae000`, a heap address, not code.

**The stop address is the operand of an indirect call, not a jump target.**
`0x1B332EA` is `call qword ptr [rdx+8]`, with `rax = [rsi+index+0x48] =
0x1441F6C20` and `rdx = [rax] = 0x20C483482078C085`. The bytes at rva
`0x41F6C20` on disk are `85 c0 78 20 48 83 c4 20` - `test eax,eax; js; add
rsp,0x20` - identical to what the run read, so nothing wrote that slot at
runtime: it holds a code address where an object with a vtable was expected, and
the "address" in every stop line is that qword plus 8, never code the title
jumped to. The chain of gating calls is therefore moot; the fault is the gate.

**Where the bad slot is built.** Not in `0x1D400D0`: that function's frame is
`0x38` bytes and it only builds a `0x10`-byte struct at `rsp+0x28`
(`{qword, qword}`, first field from `[rsi+0x30]`, second from a virtual call at
`0x1D40102`) which it passes as `rcx` to `0x1455EA1B0` at `0x1D4010C`. The
dispatcher is called one frame further in, at `0x55EA21F`, from `0x1455EA1B0`
(return address `0x55EA224`, which is the unwind's `#2`):

```
0x55EA1E3  call 0x1455F6360
0x55EA1EC  mov  [rsp+30h],rax          ; qword 0
0x55EA1F1  mov  qword [rsp+48h],0Fh
0x55EA1FA  mov  [rsp+40h],rax
0x55EA1FF  lea  r8,[rsp+30h]
0x55EA204  lea  edx,[rax+5]
0x55EA207  lea  rcx,[rsp+50h]
0x55EA20C  call 0x14614340             ; fills the buffer, returns buffer+8
0x55EA211  mov  rbx,rax
0x55EA214  lea  rcx,[rax+38h]          ; the dispatcher's object
0x55EA218  lea  rdx,[rip+11A3891h]     ; rva 0x678DAB0, "XblInitialize"
0x55EA21F  call 0x1B332B0
```

So the object is `(return of 0x14614340) + 0x38`, the call at `0x55EA20C` returns
`rcx+8` — a pointer into the caller's own `0x180`-byte frame (`rsp+0x58`, since
`rbx = 0x78ECFEBBd0` in the stop's stack dump and `0x1455EA1B0`'s body `rsp` is
`0x78ECFEBB78`) — and `[object]` is `0x145F42E00`, a descriptor in `.rdata` at
rva `0x5F42E00`. The store map therefore has to come from `0x14614340`, which
fills the buffer, not from `0x1D400D0`.

**The store map of `0x14614340`, and what it does not write.** `rcx` is the
caller's buffer, `rdx = 5`, `r8` the caller's `0x10`-byte struct; the object is
`rcx+0x38`, and the function ends at `0x56143EB`, returning `rcx`.

| offset | store | condition |
|---|---|---|
| `+0x00` | `mov [rcx],edx` (`0x561436E`), value `5` | unconditional |
| `+0x08` | `mov [rcx+8],rsi`, `rsi = 0` (`0x5614372`) | unconditional |
| `+0x18`, `+0x20` | `mov [rcx+0x18],rsi`, `mov [rcx+0x20],rsi` (`0x5614376`, `0x561437A`) | unconditional |
| `+0x08..+0x28` | two `movups` copies of `0x20` bytes from `[r8]` (`0x561437E`..`0x561438B`) | unconditional |
| `+0x28..` | `add rcx,28h; lea edx,[rsi+1]; call 0x1455EACA0` (`0x561439E`) | unconditional |

The only conditional in the whole function is the `std::string` SSO deallocate at
`0x56143AB` (`cmp qword [rbx+0x18],10h; jb`), after the fill and unrelated.

`0x1455EACA0` (`rcx = buffer+0x28`, `edx = 1`, ends at `0x55EAD54`):

| offset | store | condition |
|---|---|---|
| `+0x00` | `lea rax,[145F42DF8h]; mov [rcx],rax` (`0x55EACBE`) | guarded by `test edx,edx; je 0x55EACE9` |
| `+0x10` | `lea rax,[145F42E00h]; mov [rcx+10h],rax` (`0x55EACC8`) | unconditional once `edx != 0` |
| `+0x98` | `add rcx,98h; call [rva 6793568h]` - MSVCP140 `basic_ios` ctor | same `edx` block |
| `+0x18` | `call [rva 6793570h]` (`basic_iostream`), then vtable fixups to `145F42DF0h` | unconditional |
| `+0x18` | `call [rva 6793590h]` (`basic_streambuf`), then `mov [rdi+18h],145F42D70h` | unconditional |
| `+0x80` | `mov qword [rdi+80h],0` | unconditional |
| `+0x88` | `mov dword [rdi+88h],0` | unconditional |

**Neither function writes the `+0xD0` slot, and nothing skipped it either: nobody
wrote it.** The descriptor store at `object+0` is unconditional; the slot the
dispatcher reads is `object+0xD0 = buffer+0x108 = (member at buffer+0xC0)+0x48`,
and the three MSVCP140 constructors and the two title functions together
initialise only through `+0x90` (`[rdi+80h]`, `[rdi+88h]`). The "conditional skip
behind a call result" reading is dead; the slot lies outside what the
constructor builds, and the stack there still holds a **stale return address**:
`0x1441F6C20` is exactly the address pushed by the `call` at rva `0x41F6C1B`
(`e8 74 6b 3e 01`, next instruction `85 c0` = `test eax,eax`, then `js +0x20`,
`add rsp,0x20`, `pop rsi`, `ret`). That is why the value appears nowhere in the
image as data: it is a return address from an earlier call that used that stack
region.

**The dispatcher's own reads, which settle the shape.** `0x1B332B0` (whole body
read to `0x1B33396`): `rsi = rcx` (the object), `rdi = strlen(rdx)` (the name
length, from `0x145F407F0`), `rcx = [rsi]` then `movsxd rcx,[rcx+4]` — a
**sign-extended dword at `+4` of the descriptor**, so `0x145F42E00` is a
descriptor and `136` is a real offset, not the upper half of a vtable pointer —
`r15 = [rsi+rcx+28h]`, `rax = [rsi+rcx+48h]`; if that is null it goes to
`0x1B332F4`, otherwise `rdx = [rax]`, `call [rdx+8]` — method 1 of the interface,
which is the fault. Later the same interface is called at `[vtable+48h]` with
`(interface, name, length)` at `0x1B3336A`.

So the title tolerates an unbound interface (`rax == 0` has its own path) and
dies only on garbage: it is dispatching `"XblInitialize"` on an object it
constructed itself, through a slot its own constructor never sets. Both the
object and the descriptor come from title code (`0x14614340`, `0x1455EACA0`); no
HLE call appears in that chain.

`0x1455F6360` is title code, not one of the stubs: it returns `0x80070057`
(`E_INVALIDARG`) at `0x55F66B6` when `rcx` is null, `[rcx+8]` is null, or
`byte[[rcx+8]]` is zero, and otherwise calls `0x1455DDBE8` and returns `ebx`. Its
`eax` is kept in `esi` by `0x1455EA1B0` and never tested there.

Note for the method: the analyser stops at `0x55EA1EC` only because the 6-byte
`mov [rsp+30h],rax` does not fit the remaining window of a 64-byte dump; the
bytes are `48 89 44 24 30` and decode fine. Hand-decode from the raw bytes when
a stream ends early.

**A needle that misses its own source is a broken needle, not a missing
reference.** Derive the encoding from the raw bytes at a known site, and require
the needle to find that site before trusting a zero.

**And a section's `PointerToRawData` is not another section's.** Copying
`.text`'s `va - 0xC00` delta onto `.rdata` (whose real delta is `0x1200`) shifted
every read by `0x600` — and `.rdata` is dense with pointers, so shifted data still
looks like a vtable, a class table or a callback array. Three conclusions were
built on that before it was caught: a "return-null" method 6, a "derived vtable"
at `0x62EBEE0` (string data), and a parse of the TLS directory that produced
`callbacks 0x4000000000`. Read `PointerToRawData` from the section table for the
section you are reading, every time, and verify the first read against a value
you already know. Three separate scans in one
night came back empty for the search's fault and not the image's: `lea` searched
where the instruction was `mov` (`0x4F507B0` is `48 8b 05 f9 40 8f 04`, a
rip-relative load of rva `0x98448B0`, not the absolute-SIB form the disassembler's
`[1498448B0h]` rendering suggests); a misaligned region decoded as garbage because
the window started mid-instruction; and a 64-byte dump clipping a 6-byte
instruction, which is a tooling limit rather than a decoding failure.

### What the phone's clear is not

There is no title clear in the log to route, and there is no present to carry it.
A whole run records **12 command-list calls**, all start-up block copies (7 MB and
1 MB), and no clear of any kind. The frame loop touches only `CommandAllocator`
8 and 9, `CommandQueue` 16, 32 and 35, `Resource` 8 and `Device` 80 and 81.

### What the backend has to produce

Four slots still want their contract read from the call site before anything is
implemented:

- `CommandQueue` 16 (`+0x80`, from `0x248260E`): `(queue, pointer, 1, 0, ...)`, twice per frame.
- `CommandAllocator` 8 (`+0x40`, from `0x4E9B57E`): `(allocator, 1, ...)`, once per frame - the reset that starts a frame.
- `Resource` 8 (`+0x40`, from `0x5121894`): `(resource, 0, ptrA, ptrB, ...)`, once per frame.
- `CommandQueue` 35's exact semantics, beyond `(queue, 1, &table[0x75E7300 + index], buffer, 0)`.

Three need real work behind them: execute the recorded command stream in order
with fences at the submit (slot 32, the only site reporting through `0x4E9B660`),
reset the allocator per frame, and produce whatever `Resource` slot 8 returns.
That is the smallest version that could put a title frame on the panel.

### Reading the stop

**1,788,679** guest calls (`run264.log`; 1,746,506 in `run262`, 1,682,384 in
`run261`). Same fault address in every run since `run254`:
`0x20c48348f18950`.

The faulting instruction is named, not inferred. The old report printed the last
block's registers; mapping the signal's host pc back through FEXCore names the
instruction that faulted:

```
loader: guest stopped on signal 11 at address 0x20c48348f18950 after 1788679 calls (host thread 24655)
loader: [rsi] 0x145f42e00 index 136 interface [rsi+idx+48] 0x1441f6c61 [rsi+idx+28] 0x61f8d5a30
loader: entries at +0x28: 0x1 0x...b00 0x...101 0x...b00 0x...b50 0x...030 0x...140 0x...318 0x1441f6c61
loader: entries at +0x48: 0x...b50 0x...030 0x...140 0x...318 0x1441f6c61 0x...101 0x0 0x2dca67b17b0d 0x7754600000
loader: the faulting instruction is host pc 0x..., guest rip 0x141b332ea rva 0x1b332ea (last block was at 0x...)
```

```
0x1B332DA  mov  rax,[rsi+rcx+48h]   ; rax = 0x1441F6C61
0x1B332E4  mov  rdx,[rax]           ; reads code bytes as a vtable pointer
0x1B332EA  call qword ptr [rdx+8]   ; faults at the value it read
```

The slot holds `0x1441F6C61`, and that value is **a return address, not a
pointer**: it is the instruction after `call 0x457D1EC0` in the function
`0x41F6BF0..0x41F6C6E`, which is the error-reporting path of that function
(`0x41F6C5C call 0x457D1EC0; 0x41F6C61 mov rcx,rsi`). It is odd because the
call is five bytes long, not because anything tagged it. So the dispatch frame is
reading **an uninitialised stack slot that happens to hold a stale return address
from an earlier error path on the same thread**, and its `test rax,rax` cannot
catch that because the leftover is non-null. The words beside it confirm it: they
mix plausible pointers with values like `0x2dca67b17b0d` and `0x7754600000`.

The dereference of that return address reads the function's code bytes as a vtable
pointer — `[0x1441F6C60]` is `0x20c48348f1894801` — which is why the faulting
address never moves. No `lea` in the image targets `0x41F6C60`, the value appears
nowhere in the file, and no relocation covers that rva.

**The structure is a stack local of the caller.** The chain into the dispatch
frame:

```
0x55EA20C  call 0x5614340         ; fills a 0x28-byte sub-object, returns its address
0x55EA214  lea  rcx,[rax+38h]     ; the structure handed to the dispatch frame
0x55EA218  lea  rdx,[0x14678DAB0] ; "XblInitialize"
0x55EA21F  call 0x1B332B0         ; resolve this name against that structure
```

`0x5614340` fills the first 0x28 bytes of the local (kind `5`, then 32 bytes
copied in from the caller's own local, then a string cleared) and returns its
address. The slot the fault uses is `[rsp+50h+0x108]` in that frame — inside the
caller's local, four words past the part `0x5614340` initialises, which is why it
holds leftovers rather than an object.

**There is no store into that slot, because it is not in the frame.** The caller
spans `0x55EA1B0..0x55EA318` (`.pdata` unwind rva `0x679AD74`). It hands the
dispatch a pointer that resolves to `[rsp+0x78]`, and the dispatch indexes it with
the dword at `[[rsi]+4]` — `0x88`, read from a **static descriptor in `.data`** at
rva `0x5F42E00`. With the slot at `[rsi+0x88+0x48]` that lands near `rsp+0x158`, **inside the
caller's `0x180`-byte frame but past everything it constructs**, and no
instruction in the caller writes it: the caller initialises only the first `0x28` bytes (through
`0x5614340`) and later stores a descriptor of the same family (`0x145F42DF0`, ten
bytes before the one the dispatch used) at `[rsp+0x78+index]`. So the dispatch is
reading **past the object it was handed**, at an offset supplied by static data,
and the residue it finds belongs to an older, deeper frame.

**The residue's origin is an unimplemented HLE method, and the HRESULT is
`0x80004001`.** `run264.log` carries the whole chain, at calls 36740 to 36745:

```
call 36740 xgameruntime.dll!QueryApiImpl#1   return 0x1455de08c  args 0x145f41040 0x145f41040 out
call 36741 xgameruntime.QueryApiImpl!#29#1   return 0x1455de02f  args 0x7754600000 0x145f41040 out
      hle: QueryApiImpl slot 29 asked for xgameruntime.Api29.cb7d3b07 -> 0x77518b6000
call 36744 xgameruntime.QueryApiImpl!#12#1   return 0x1455dd7f4  args 0x7754600000 0x1 0x1 0x1471b90a0
      hle: xgameruntime.QueryApiImpl slot 12 unimplemented, from 0x1455dd7f4, args ...
call 36745 xgameruntime.QueryApiImpl!#2#1    return 0x1455dd807  args 0x7754600000 0x1 0x1 0x1471b90a0
```

`0x1455DD7F4` is the return address inside `0x55DD794`, right after the virtual
call it makes through `[vtable+0x60]` — slot 12 of the object the activation
returned. This loader answers every unimplemented slot with `0x80004001`
(E_NOTIMPL), so `test eax,eax; js` at `0x55DD7D9` takes the failure path, `ebx`
carries `0x80004001` out of `0x55DD794`, and the `js` at `0x41F6C22` reports it
(line `0x8C`, code `0xAFD55B5`). That call is the residue's origin, and it is a
loader gap: **`xgameruntime.QueryApiImpl` slot 12**, called as
`(object, 1, 1, out)` and followed by a release through `[vtable+0x10]`.

**Slot 12 is implemented and it succeeds; the stop moved and then held.** The arm
hands out a loader object for the unnamed interface instead of inventing a handle,
and logs every call made on it. Two consecutive runs, same result:

| run | calls | fault address | slot value |
|---|---|---|---|
| `run265` | 1,774,237 | `0x20c483482078c08d` | `0x1441F6C20` |
| `run266` | 1,789,988 | `0x20c483482078c08d` | `0x1441F6C20` |

`hle: QueryApiImpl slot 12 handed out 0x... into 0x...` appears twice per run, so
the initialisation the title reported as failed now succeeds. What the run stops on
is the **same instruction** with a different leftover, and the new leftover proves
what the dispatcher is reading:

```
loader: entries at +0x28: 0x1 0x6788771e10 0x141cf8f0f 0x6788b92101 0x7681e5c000 0xfffffffffffffffe 0x14004b95b 0x6788771e10 0x1441f6c20
```

`0x1CF8F0F` is the return address after `call 0x1CF8F00` in the builder at
`0x1D400D9`; `0x41F6C20` is the return address after `call 0x55DD794`; `0x4B95B` is
another return address from the same chain. The region the dispatcher reads as an
interface table holds **the call chain's own return addresses** — it is the stack,
not a table, and the object it was handed ends well before that offset.

**The builder says the field has room and nobody writes it.** `0x1D400D0` is a
constructor: it takes the object in rcx, initialises it through `0x1CF8F00`,
initialises the sub-object at `+0x20` through `0x41F6BF0` (which is what needs
slot 12 and yields the handle at `+0x30`), builds a **16-byte local**
`{handle, value}` at `[rsp+0x28]`, stores a virtual call's result in its second
half, and calls `0x55EA1B0` with that local as the only argument:

```
0x1D400E7  mov  rax,[rsi+30h]     ; the handle slot 12 wrote
0x1D400F0  mov  [rdi],rax         ; local[0] = handle
0x1D400F3  call 0x4F507B0
0x1D40102  call qword ptr [rax+18h]
0x1D40108  mov  [rdi+8],rax       ; local[8] = result
0x1D4010C  call 0x55EA1B0         ; rcx = &local
```

`0x55EA1B0` then builds its own wrapper inside its own frame (`0x5614340` fills
`0x28` bytes from `[rsp+0x50]`, `0x55EACA0` continues at `[rsp+0x78]`) and hands
`wrapper+0x38` to the dispatcher with the name `XblInitialize`. The dispatcher
reads `[wrapper+0x38]` — the static descriptor at rva `0x145F42E00`, whose `+4`
dword is `0x88` and whose `+8` dword is `0x98` — and then reads
`[wrapper+0x38+0x88+0x48]`, which lands at `rsp+0x158`.

That address is **inside** the frame's `0x180` bytes, so the object has room for
the field; it is not a read past the object. But no instruction in the frame writes
it: the canary is at `0x170`, the string locals at `0x30`–`0x48`, `0x5614340` covers
`0x50`–`0x78`, `0x55EACA0` covers `0x78` onwards, and `0x90`, `0x98`, `0x110` and
`0x20` are written elsewhere. So the field is **uninitialised**, and what it holds
is the call chain's own return addresses.

**Neither a missing zero nor a registration call: the field is simply never
touched.** Three negative results, each measured:

- **No bulk zero over the frame.** `0x55EA1B0..0x55EA318` and
  `0x5614340..0x56143EB` contain no `rep stos` (`F3 AA` / `F3 AB`), and the frame
  calls no `memset`: its only calls are `0x55F6360`, `0x5614340`, the dispatcher,
  `0x55EAFC0`, `0x5614610`, `0x55EA720`, `0x5613720`, and two MSVCP140
  destructors — `~basic_ios` at `0x55EA2BA` (on `[rsp+0x98]`) and `~basic_iostream`
  at `0x55EA2C8` (on `[rsp+0x110]`). The region around `0x158` sits between those
  and the canary at `0x170`, and nothing addresses it.
- **No registration into the frame.** The static descriptor at `0x5F42E00` is
  reached by `lea` at 16 sites, all in the same `0x55E…`/`0x561…` dispatch family;
  its `+0x10` target (`0x6772380`) is referenced by no `lea` at all, only by one
  qword in `.data`. Nothing outside this frame writes into it.
- **The descriptor carries no table.** `0x6772380` holds the qword `1` followed by
  small integers, and the neighbouring descriptor `0x5F42DF0` is referenced by 44
  sites in the same family — these are type descriptors for a dispatch macro, not a
  registry with an entry to fill.

So the title reads a field of its own object that nothing in the object's
construction, the frame, or the descriptor ever writes.

**The dispatcher is `std::ios_base` word access, and the field is a `pword`
slot.** Following the null branch answers the question the probe was meant to
answer, and it renames everything:

```
0x1B332CB  mov    rcx,[rsi]        ; the index holder
0x1B332D1  movsxd rcx,[rcx+4]      ; the index itself: 0x88
0x1B332D5  mov    r15,[rsi+rcx+28h]  ; iword array element
0x1B332DA  mov    rax,[rsi+rcx+48h]  ; pword array element
0x1B332E2  je     0x1B332F4          ; the null path
0x1B332F4  add    rcx,rsi
0x1B332F7  call   qword ptr [0x67937A0]  ; MSVCP140.dll!?good@ios_base@std@@QEBA_NXZ
0x1B33302  test   al,al
0x1B33304  je     0x1B33396
```

`0x67937A0` resolves to `std::ios_base::good()`. So `rsi` is an `ios_base`-derived
stream, `[[rsi]+4]` is an `xalloc` index, `+0x28` is the iword array and `+0x48` is
the pword array. The "interface" the dispatcher calls a virtual on is a **user
pointer stored in a stream's pword slot**, and the slot is read *raw* — the checked
`pword(index)` accessor is not used, so the array is assumed already large enough
for index `0x88`.

**The null path does not fault.** `test rax,rax; je` goes to a branch that only
calls `ios_base::good()` and tests the result, so a null slot is handled as an
ordinary "not registered" case.

**The zero-stack probe is inconclusive by construction.** `run267` with
`GDK_ZERO_STACK=1` zeroed `0x8000` below the stack top on 33 threads at thread
start, and the read still found `0x1441F6C20` at the same fault address
(`0x20c483482078c08d`, 1,711,016 calls). The region is written by the call chain
*after* thread start and before the read, so zeroing the stack at creation cannot
make the field read zero. Answering "what if it were zero" needs a hook inside
`0x55EA1B0`, which the int3 machinery cannot provide (a mid-block resume faults).

**The run reaches the command lists long before it crashes.** First occurrences
in `run266.log`:

| call | first line |
|---|---|
| `d3d12.CommandQueue` slot 35 | 1,626 |
| `d3d12.CommandQueue` slot 16 | 1,640 |
| `d3d12.CommandQueue` slot 32 | 1,667 |
| `xgameruntime.QueryApiImpl` slot 25 | 135,611 |
| `QueryApiImpl` slot 14 | 135,667 |
| `QueryApiImpl` slot 13 | 135,677 |
| the fault | 135,859 |

The title is issuing command-queue work within the first two thousand lines and has
made more than ten thousand calls to each of slots 16, 32 and 35 by the time it
stops. So the stream/dispatch stop is **not on the initialisation path**: it
happens interleaved with command submission, which makes it a side path that is
still worth clearing but no longer a gate in front of the backend.

**Failures answered before the stop.** Every unwritten method logs and returns
`E_NOTIMPL`, so the log is a census of the title's unmet expectations. Besides the
D3D12 families, the runtime slots answered with a failure are: `QueryApiImpl` slot
4 in shapes the configuration arm does not cover (8 times), and slots 3, 13, 14,
15 and 25 (4 each). Slots 13, 14 and 25 are called within 200 lines of the fault,
from `0x55DD883`, `0x55DD90C` and `0x55DDC3A` — the same subsystem that owns the
stream dispatch.

**The three late failures are one interface, and none of them is the stream
registration.** Slots 13, 14 and 25 are methods of the *same* object the title
activates for interface `145f41040`, and every site has the same shape — activate,
call one method, release through `[vtable+0x10]`, return the result:

| slot | vtable offset | call site | arguments | returns |
|---|---|---|---|---|
| 12 | `+0x60` | `0x55DD7F4` | `(this, 1, 1, &handle)` | HRESULT, handle written |
| 13 | `+0x68` | `0x55DD883` | `(this, rbp, rsi, rdi)` | HRESULT |
| 14 | `+0x70` | `0x55DD90C` | `(this, rbp, esi, rdi)` | HRESULT |
| 25 | `+0xC8` | `0x55DDC3A` | `(this, rdi)` | **a byte, in `al`** |

None of the four receives a stream, and the object they are called on is a heap
object the activation returned (`0x7681E5C000` family), not the stack stream the
dispatcher reads. So none of these calls registers the stream member, and the
stream's missing member is still unexplained.

**Why there is no swap chain, as far as the evidence reaches.** The title imports
**no `dxgi.dll` at all**; its graphics enter through `d3d12_xs.dll` —
`D3D12XboxCreateDevice`, `D3D12ConfigureVirtualMemoryX`,
`D3D12SerializeVersionedRootSignature`. The only DXGI-shaped objects in the whole
run are touched three times each:

| object | slots | calls |
|---|---|---|
| `dxgi.Adapter` | 7, 2 | 3 each |
| `dxgi.Device` | 7, 2 | 3 each |
| `dxgi.Output` | 21, 2 | 5, 3 |

No factory object is ever created or queried, so the run contains **no object that
could create a swap chain**. The presentation path is therefore not a rejected
call: it never starts. On this title's Xbox path the presentation surface comes
from the device extension, so the gate is one of the `d3d12.Device` slots this
loader rejects — the rare ones being slot 55 (from `0x247A5C8`,
`(this, ptr, 1, ptr, …)`), slot 61 (`0x12B981E`), slot 67 (`0x24800DB`), plus slot
80, which is answered *success with the out pointer left zero*.

**The three bulk command-queue slots, read from their call sites.** All three are
virtual calls on the queue (`r15`), and all three are followed by the same error
helper `0x4E9B660`:

| slot | offset | arguments at the call | what follows |
|---|---|---|---|
| 16 | `[rax+0x80]` | `(queue, rdx=[rsp+98h], r8=rsi)` | result checked |
| 32 | `[rax+0x100]` | `(queue, edx=[r12+38h], r8=&[rsp+100h], r9=&[rsp+C0h])` | result checked |
| 35 | `[rax+0x118]` | `(queue, edx=r13d, r8=&[rsp+190h], stack 3)` | count `r13d` tested, buffer filled |

Their indices are the Xbox extension's, not DXGI's — `[rax+0x118]` is the 35th
entry, far past `ID3D12CommandQueue`'s twelve methods — so they are
`ID3D12CommandQueueX` methods. `HleObjectNew(kind, 160)` sizes tables by **slot
count**, so all three are inside our stub table; the dispatch naming is not a
mapping artefact.

**The rejected device slots are interface requests, and that is the presentation
gate.** Slots 55, 67 and 86 all take a **16-byte interface id** from a static,
obfuscated table (rva `0x61E06B8` for the common one — its bytes are a GUID, not a
description struct) plus an out pointer:

| slot | offset | call site | shape | calls |
|---|---|---|---|---|
| 86 | — | `0x2479A8D` | `(this, ptr, guid, out, …)` | 39,731 |
| 55 | `[rax+0x1B8]` | `0x247A5C8` | `(this, ptr, count, out1, ptr, guid)` | many |
| 67 | — | `0x24800DB` | `(this, ptr, guid, out, 0x10, ptr)` | 42 |

So the title is asking the device for **extension interfaces by GUID**, thirty-nine
thousand times for one of them, and this loader refuses every one. An Xbox title
creates its presentation surface through such an extension, which fits the DXGI
inventory exactly: no factory, no swap chain, because the interface that would
create one is never handed over.

**Slot 80's lie is gone.** It now hands out a real loader object
(`d3d12.PacingHandle`) instead of answering success with the caller's zero, and the
run is unchanged: **1,769,128 calls, `0x20c483482078c08d`** (`run268`). The title
files the value in a four-entry ring at `0x24826A0` and stores it in a table; it
dereferences nothing on the path we can see, so the change is invisible downstream —
which is what a correct fix for a hand-out should look like.

**The interface requests are probes, and the title never calls a method on what it
gets.** Slots 86, 55 and 67 now hand out a real loader object per distinct id, named
after the id, and the run is unchanged:

| id | asks | method calls on the object |
|---|---|---|
| `iface.00300f99` | 39,725 | **0** |
| `iface.f3305a76` | 6 | **0** |

Not one slot call on any handed-out interface, not even a release. So the title is
checking **availability**, not using the interface: it asks, reads the HRESULT, and
discards the pointer. `run269` still stops at **1,790,727 calls,
`0x20c483482078c08d`**.

That makes the interface request a supported option rather than the gate: answering
success does not change what the title does next, and the presentation surface is
still not created. The gate is elsewhere, and the objects are a correct
implementation of a probe whose answer the title ignores.

**A page watch cannot catch the store that fills it.** The slot is a stack local
(`slot is top-0x1328` from the guest stack top), and mprotecting the thread's own
active stack page kills the run at the next push: `run263` armed the watch on
`top-0x1328` and died 1,043 lines in, during `XMemAllocatePhysicalPages`, long
before the dispatch. The writer was named by reading the caller instead.

### Slot 4 is the runtime's configuration, and it is answered

The wrapper at rva `0x55DEAF4` is `f(count, buffer, out)`: it fetches the runtime
object, calls `[vtable+0x20]` (slot 4) with those three, calls `[vtable+0x10]`
(slot 2) with the same, and returns slot 4's HRESULT. The `(0x20, buffer, out)`
call is the one the run depended on: the title hands over a 32-byte buffer and then
compares its contents, so the call's job is to put the runtime's **build
configuration** there.

Read out of the four comparison sites, each of which builds its expected string on
the frame by XOR and compares it with `strncmp`:

| site | cipher it builds | the branch on a match |
|---|---|---|
| `0x3DDA59E` | `"RETAIL"` | `0x3DDA6D6`: `mov ecx,2` then the fail-fast |
| `0x3DDA601` | `"CERT"` | `0x3DDA6E0`: success path into `0x3DDA6F9` |
| `0x3DDA639` | `"RKTR.99"` | `0x3DDA6E4`: success path |
| `0x3DDA67E` | `"CERT.DEBUG"` | `0x3DDA6E6`: success path |

The loader answers `"CERT.DEBUG"`: a run under this loader is a certification
environment, not a retail one, and the branches agree — retail is the only answer
that fails. With that, the fail-fast at `0x3DDA76B` is gone from both runs.

The cipher decoder is not obvious and cost two wrong readings; the bytes at each
site are a constant XORed with the *index* of the byte, so the plaintext never
appears in the image. `run250.log`'s `GDK_SLOT4` dump of the stack at the trap is
the cipher of the branch that had already failed, which is why writing it into the
buffer (`run252`) changed nothing.

### The title runs inside the app

The packaging proof landed this session: the loader is a library in the APK, in the
same process as the Vulkan host, and the title executes on the phone from there.

- `libvictoryloader.so` (AArch64, 16 KB aligned, `SONAME libvictoryloader.so`) is a
  recorded `DT_NEEDED` of `libvictory_android.so`; both are in
  `lib/arm64-v8a/` in the APK, so Android resolves the dependency from the package.
  `apps/victory-android/build.rs` supplies the link search, which is the only reason
  the app crate needs a build script.
- The boundary is `victory_loader_start(game, argc, argv, host)` and
  `victory_loader_stop()`, with one table of function pointers in: a present
  callback and a log callback.
- The app has no shell to give the loader a command line, so it reads one from
  `files/victory/loader.args`, one argument per line. That is where
  `files:7002` comes from.
- The loader's own `printf` reaches logcat through a pipe drained by a thread of
  the library's own, and every exit path flushes it first (`LoaderExit` →
  `VictoryLoaderLogFlush`, which waits for a marker line to come back out). A bare
  `_exit` used to discard the fault report — the lines that matter most.

From logcat, in order: `victory_android: Vulkan host ready width=3120 height=1440`,
`bridge: the loader's command line path=… count=1`, `bridge: starting the title
through the loader library`, `loader: content -- remote stream -- local (none),
remote 127.0.0.1:7002`, the image map and the 4 monitor hints, then the calls. App runs reached
**1,845,720** and **1,780,762** calls at the slot 4 fail-fast, and with the
configuration answered, **1,814,174** calls at the new stop — the same fault
address the probe reaches, so the two runs are still one run. The host's swap chain runs the whole time (`presenting
frames=N fps≈60 extent=3120x1440`) and its clear covers 93.8 % of a 3120x1440
rotation-1 screen, so **the screen is the host's clear, not the title's picture**:
`adb screencap` mid-run reads a single flat colour that changes between captures
(measured `(80,148,217)` at 8 s and `(254,107,217)` at 16 s). Nothing of the
title's has been presented.

Three traps on the way here, all of them this session's, all worth not repeating:

1. **A socket needs `android.permission.INTERNET`, even to loopback.** Without it
   the loader's `socket()`/`connect()` to `127.0.0.1:7002` fails, the content
   source answers "not found", and the title exits 3 with no request ever reaching
   the file service. The probe never hit this because `adb shell` runs as `shell`.
2. **`victoryloader.so` cannot satisfy `-lvictoryloader`.** The linker wants
   `libvictoryloader.so`; the library is built with CMake's default prefix now and
   the APK carries the `lib` name.
3. **`argc` counts the program name.** `victory_loader_start` passed `argc + 1`, so
   `LoaderMain` saw a count of 1 and printed `usage: fexloader <title.exe>`; the
   copy loop then read `argv[argc]` and the run died on a null in `strncmp`.

### Core Audio is walked, and each step named the next

The dataflow the title drives, in the order the run reached it, every one of them
logged with what it asked for:

| call | answered with |
|---|---|
| `CoCreateInstance` MMDeviceEnumerator | an enumerator object |
| `GetDefaultAudioEndpoint(flow 0, role 0)` | one render endpoint |
| `Activate(IAudioClient)` | an audio client |
| `GetMixFormat` | 48 kHz, two channels, sixteen bits |
| `AcpHal!ApuCreateHeap(0x1C700000, 0x226E00)` | the range the title mapped |
| `AcpHalAllocateShapeContexts` | a real 0x226E00-byte pool, pointer written at description `+0x38` |
| `AcpHal!ApuAlloc(_, 0, 0x222E00, 0x800)` | a real, alignment-honouring block |

The shape-context contract was read from the caller rather than guessed:
`0x43AEC80` reads description `+0x38` and clears `count * 64` bytes there, so the
pointer belongs in the description and the *status* is the return value. Returning the
pointer in `eax` made the title's `test eax,eax / js` take its failure path — one
`int3` later, that was visible.

Nothing plays a sample. The render buffer is real memory the title writes into and
the frames are counted, and every one of these calls says so in the log.

### The title now reaches its own GPU wait

The two instructions below the fence call were the first gap in the emulator rather
than in this loader. The title's fence-wait loop (rva `0x4FB0BD0`) spins with AMD
Zen's `monitorx` (`0F 01 FA`) and `mwaitx` (`0F 01 FB`), which FEXCore has no decoder
entry for — CPUID reports `MONITORX` as absent (`CPUID.cpp:1115`) and the opcode
tables mark both `TYPE_PRIV`, so the run stops with `SIGILL` at the first one.

They are safe to remove and there are exactly four sites in the image (two each, all
inside that loop). The loop reloads the value it polls immediately after each hint
(`0x4FB0BDA`, `0x4FB0C03`) and never reads their result, so `nop` in their place
leaves it correct and merely spinning instead of sleeping (`PatchMonitorHints`):

```
loader: monitorx at 0x144fb0bd7 replaced with a nop
loader: mwaitx at 0x144fb0c00 replaced with a nop
loader: monitorx at 0x144fb0d21 replaced with a nop
loader: mwaitx at 0x144fb0d52 replaced with a nop
```

With those four bytes gone the run goes from **1,062,590 calls to 444 million** and
never faults. It does not crash now: it waits. The watchdog's stall report names
where — eighteen worker threads parked in `WaitForSingleObject` from `0x14221C3C2`
and one thread polling the fence loop at `0x144FB0C27`:

```
loader: each thread is in:
  host 16657: Sleep(0x1) from 0x1423caaa8
  host 16680: Sleep(0x0) from 0x144fb0c27
  host 16661: WaitForSingleObject(0x120) from 0x14221c3c2
```

That is the title waiting for submitted work to complete. Nothing completes it
because there is no backend, so the next unit is an execution model, not a stub.

### Two walls were the loader's, not the title's

Both of the stops before this one were frontend gaps, and neither was an
instruction the emulator failed to implement.

1. **A fault at host pc zero was a null frame pointer.** Every break the emulator
   raises — an unimplemented instruction, an `int3`, a fast-fail — leaves its block
   through `Pointers.GuestSignal_SynchronousFault` and that stub then calls
   `Pointers.SynchronousExceptionHandler`. Nothing in the emulator assigns that
   field: it is the frontend's, and FEX's own frontends (its Linux thread manager,
   its Windows module) fill it in. This loader never did, so the stub called
   address zero and the run reported as a host fault at pc `0x0` with the guest
   registers intact and no indication of what had happened. It now installs
   `LoaderSynchronousException`, which names the exception and exits:
   `loader: guest exception signal 5 trap 3 code 0x80 at rip 0x142482453` — that
   is the title's own `int3` at rva `0x2482452`, its fail-fast for an unexpected
   HRESULT, not a missing host instruction.

2. **`clzero` was answered from the host, not assumed.** The title clears frame
   objects with `clzero` (rva `0x4E8AA70`), which the emulator can map onto the
   host's cache-line zeroing. That is only correct where the host zeroes a block of
   the same size, so the loader reads `DCZID_EL0` and sets the flag from it:
   `loader: DCZID_EL0 0x4: zero-block 64 bytes, permitted 1 -> clzero supported`.
   On this device the flag is genuinely on; it is not a fudge to get past a stop.

### The instability was ours, and it is fixed

For a stretch the same binary stopped anywhere between 149,000 and 169,700 calls,
with two different faults. The flipping condition was in this loader:

`D3D12SerializeVersionedRootSignature` is answered by a walker
(`SerializeRootSignature` in `Probe/loader.cpp`) that reads the *guest's* root
signature description — a version, a parameter count at `+0x08`, a parameter array
at `+0x10`, samplers and flags — and walked `parameter` and `samplers` entries
without bounding either count. The title builds that description in place and
reuses the same address, so a run that read it mid-build got `parameters = 0xDB`
(219) and walked off the end of guest memory: the crash landed inside the loader
with `rax 0xdb` every time.

Now the walk clamps to 64 parameters, 64 samplers and 32 ranges per table, and logs
the counts it was given: `version 2, 2 parameters at 0x...`, `0 samplers` then `3`,
`1`, `14` at the same description address — the title really does rewrite one
description per call. Two runs after the fix: 168,061 and 168,147 calls, both at the
packer stop, a spread of 86 calls rather than 20,000.

**Rule: guest data never bounds a walk this loader performs.** Counts, lengths and
indices that come out of guest memory are clamped before they index anything the
loader reads. `SerializeRootSignature` was the first violator; every later walker
inherits the rule. Audited so far: the root-signature walker (bounded), the
descriptor view writer (fixed-size copies, safe), the physical-page arm (bounded by
the caller's own count).

### Every frame pointer is accounted for

The pc-0 bug was one unset function pointer, so the loader now audits all of them
once at startup (`ReportFramePointers`, from `run225.log`):

```
loader: frame pointers: 4 unset of 39 named, 0 of 47 fallback pairs, 0 of 42 named constants
loader: frame pointer ThunkCallbackRet unset
loader: frame pointer ExitFunctionEC unset
loader: frame pointer DispatcherLoopTopEnterEC unset
loader: frame pointer DispatcherLoopTopEnterECFillSRA unset
```

Three of the four are ARM64EC entry points, read only inside
`#ifdef ARCHITECTURE_arm64ec` blocks (`Dispatcher.cpp:167`, `BranchOps.cpp:92`), and
this build is not ARM64EC. The fourth, `ThunkCallbackRet`, is assigned by
`ContextImpl::ExecuteThread` (`Core.cpp:391`) immediately before the dispatcher
starts, so the audit runs before it is due. Everything else is filled by
`Dispatcher.cpp:2730` and `JIT.cpp:656` before the guest runs. No other `Pointers`
field is left for a latent pc-0 fault to find.

### What has cleared previous stops

1. **`atoi` wraps; ours clamped.** The staging record's 64-bit-wide fields mean
   `14532` bytes and "not owned", not `INT32_MAX` and "owned".

2. **Device slot 74.** A heap over the 99,776-page physical block the title maps
   at `0x60B3D20000`.

3. **The `xg_xs` surface — interface only.** `XGSuggestSwizzleMode` answers linear
   at description `+0x2C`; `XGCreateTextureComputer` returns an object holding the
   description; **slot 8 answers `S_OK` and moves no texels**.

4. **`IDStorageFactory` slot 10 — the queue**, from a description carrying a
   request limit, a mode byte and the device name `fiDeviceDirectStorage`.

5. **`IDStorageFactory` slot 5 — the status array** (`CreateStatusArray`), which
   is what the frame pump polls; with it in place the title advanced 58,633 calls.

6. **`IDStorageQueue` slot 3 — `EnqueueRequest`, and it now performs the load.** The
   source is one of the loader's own `IDStorageFile` objects (its first quadword is
   a table of thunks, which is what gave it away), opened here as `G:\shaders.rpf`,
   and every chunk begins `78 DA` — a **zlib** stream that expands to one 64 KiB
   page. The loader reads `stored` bytes at the request's offset through its own
   file layer, expands them with `uncompress()`, and counts the request complete
   only when zlib returns `Z_OK` and the expanded length matches. The status array
   is therefore truthful: completed equals enqueued after each request, and the
   outstanding count never prints. This took the run from 156,553 to **169,343**
   calls with no expansion failures.

   The
   builder at rva `0x28C9960` lays the request out as:

   | Offset | Meaning | Example |
   |---|---|---|
   | `+0x00` | options | `1` |
   | `+0x08` | destination | `0x670770D800`, stepping `0x10000` per request |
   | `+0x18` | destination length | `0x10000` |
   | `+0x20` | source (the archive mapping) | `0x64CFEA4000`, constant |
   | `+0x28` | file offset | `0x10581D60` |
   | `+0x30` | stored size | `0x4594`, a third of the destination |

   The second argument is a decoded compression block, `0x14` bytes before the
   request (`arg2 = arg1 - 0x14`), produced by `0x14550DB40` from a packed 64-bit
   record — `type 3` in it is a 64 KiB page (`0x10000 - (bits >> 16)` bytes
   remaining). So the request is **a compressed chunk to expand**, not a copy, and
   six of them are enqueued per run.

The functions behind the previous stops, for the next reader:

| Function | Role | Evidence |
|---|---|---|
| `0x28C7780` | parses `memory:$<addr>,<a>,<b>:` into a staging slot, `atoi` twice | run135/run136 |
| `0x49120` | the release; `0x49153` tests the owned byte | unwind rva `0x49172` |
| `0x1E6C110` | the physical pool and the slot 74 heap request | run139 |
| `0x16F7100` | texture description in, computer made, per-mip `+0x40` call | run141/run142 |
| `0x28C9460` | builds the 128-byte `sdsm` job object: factory slot 5 then slot 10 | run143 |
| `0x28C99A0` | builds a request description and calls queue slot 3 | run147 |
| `0x4F657A0`, `0x4F65820` | the per-frame pump: polls the status array, then drains | run145 |
| `0xABFAE0` | the format/alignment calculator that calls device slot 108 twice | run146 |
| `0xCC28E0`, `0xCC2960` | the format packer and its null-base arithmetic | run149 |

## Reproduce a run

Two runs exist in this port; do not confuse them. The **loader run** below is
FEXCore plus `fexloader` as a shell binary: fastest to iterate, prints to stdout.
The **app run** is the same loader inside the APK, in the process whose Vulkan
swap chain is on the screen, and its log is logcat. Both reach the same stop; the
nth call differs by a few thousand because the app does the storage and render
work in the same process.

The device, the tunnel pair, and the loader's C++ belong to the port thread. Do
not take them while it is running; ask it for a slot instead.

**Build** (the CMake cache is already configured; this relinks the loader):

```powershell
cmake --build <worktree>/.scratch/fex/build-android --target fexloader -j
```

The cache records the configuration, if it ever has to be built from scratch:
NDK r27c's `android.toolchain.cmake`, `ANDROID_ABI=arm64-v8a`,
`ANDROID_PLATFORM=android-34`, `CMAKE_BUILD_TYPE=Release`, Ninja,
`BUILD_TESTS=False`, `BUILD_FEXCONFIG=False`, `BUILD_THUNKS=False`,
`ENABLE_LTO=False`. The binary lands at `.../build-android/Bin/fexloader`
(38 MB, unstripped).

**Deploy, launch, capture** are one command: the harness does all three.

```powershell
cd <worktree>/.scratch
python run.py run200.log                                                   # plain run
RUN_ENV="GDK_STAGING=0x1478f6280" python run.py run201.log                 # with the staging dump
RUN_ENV="GDK_WATCH=0x1478f6000 GDK_STAGING=0x1478f6280" python run.py run202.log
```

`run.py` does, in order: `adb push fexloader /data/local/tmp/`, `chmod 755`,
two `adb reverse` tunnels (image on `tcp:7001` → host 7136, the title's data
folder on `tcp:7002` → host 7137), serves the image bytes and the data folder as
HTTP with ranges, runs
`adb shell [ENV=value ...] /data/local/tmp/fexloader tcp:7001 files:7002`, and
writes stdout to the log you named. `IMAGE`, `DATA`, `BINARY` and the ports are
constants at the top of `run.py`; the dump lives outside the repository and is
~120 MB of image beside a ~76 GB data folder. There is no `adb logcat` step:
this binary prints to stdout, and the harness is the capture.

A healthy start, in order, is
`loader: tcp:7001 image base 0x140000000 entry 0x56a1ec8 size 0xb06d000 sections 10`,
then `loader: stubs ...`, `.pdata at RVA 0xabcf000, 299257 entries`, and the
import modules. `watchdog armed, 30000 ms of silence is a stall` is normal, not a
finding.

The stop count is not bit-exact: the last seven runs ranged 93,359–93,445
calls. Compare the shape of the stop, not the last digit.

**The app run** is the one on the phone's own screen: the same loader, packaged as a
library inside `apps/victory-android`, started by the activity, its log going to
logcat. This is the run that has to be healthy for a player; the probe above is the
one to debug in.

```bash
# 1. the loader library (PIC tree, not the executable tree)
cd .scratch/fex/build-bridge && ninja victoryloader        # -> Probe/libvictoryloader.so
# 2. stage both libraries into the APK's lib directory
cp Probe/libvictoryloader.so       <repo>/android/app/src/main/jniLibs/arm64-v8a/
llvm-strip --strip-unneeded .../jniLibs/arm64-v8a/libvictoryloader.so
# 3. the app crate links against it through build.rs, which searches that directory
cargo build -p victory-android --target aarch64-linux-android --release
cp target/aarch64-linux-android/release/libvictory_android.so .../jniLibs/arm64-v8a/
# 4. the package
cd android && ./gradlew --no-daemon assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
# 5. the content source: the phone reaches this machine's file service over a reverse tunnel
python .scratch/serve.py                    # binds 127.0.0.1:7137
adb reverse tcp:7002 tcp:7137
# 6. the loader's command line, read from the app's files directory
printf 'files:7002\n' > loader.args
adb push loader.args /data/local/tmp/ && adb shell "run-as com.victory.android cp /data/local/tmp/loader.args files/victory/loader.args"
# 7. run it
adb logcat -c && adb shell am start -n com.victory.android/android.app.NativeActivity
adb logcat -d -v brief | grep victory_android::bridge
```

The title itself is pushed once to
`/data/user/0/com.victory.android/files/victory/title/` (the title's executable);
`adb install -r` keeps it. The build needs the NDK toolchain and `libclang` for
bindgen (`BINDGEN_EXTRA_CLANG_ARGS` with the NDK sysroot and resource directory,
`CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=clang.exe`); `scripts/android/env.sh`
holds the same settings for the scripted path.

Reading the app's log: the loader's own lines are the ones without a module prefix
(the host logs them verbatim), and the host's are prefixed `victory_android::`.
`presenting frames=N fps=… extent=3120x1440` is the host's own swap chain, not the
title. `the title presented; this host draws the frame` is the line that means the
title's `Present` reached the surface — it has not been seen yet.

## Diagnostic switches

All four are read from the loader's environment — the tokens before the binary
on the `adb shell` line, which `RUN_ENV` places there. **All are inert unless
set**: an unset `GDK_WATCH` or `GDK_STAGING` changes nothing in the run.

| Switch | Value | What it does |
|---|---|---|
| `GDK_WATCH` | hex address | Puts the 4 KiB page containing it under a write watch, armed at the first import and re-armed after each report. The first store into the page prints `loader: store N into 0x… is at guest rip 0x… (rva 0x…)` with 32 bytes around the RIP. 256 samples, then it stops reporting. |
| `GDK_WATCH_AT` | hex word | With `GDK_WATCH`, ignores every store in the page except this exact word, so the sample budget is spent on the address you asked about. |
| `GDK_STAGING` | hex table | At a trap, dumps up to 64 entries at that address, `0x18` bytes each: base (`u64` at +0), size (`u32` at +8), offset (`u32` at +0xC), flag (`u8` at +0x10). One `staging slot N:` line per non-empty slot. |
| `GDK_D3D_EXPLORE` | any | Steps over the first deliberate trap and lets the title continue; unimplemented D3D methods answer `S_OK` instead of `E_NOTIMPL`. What follows is not trustworthy — use it to see the next step, not to read state. |
| `GDK_SLOT4` | any | Dumps the first twelve calls to `xgameruntime.QueryApiImpl` slot 4 (count, buffer, the first 48 bytes of it, out, caller), what `[0x146794840]` holds and whether that is an import stub or an address in the image; and, at a trap, the guest registers, the top of the stack, and the two sides of the `strncmp` the trap sits behind. Nothing is answered by it. |

Always on, not switches: the watchdog (30 s without an import is reported as a
stall with an unwind), the trap-site report (trap byte, jump thunks, unwind), and
the title-driven import narration (`trace:`), which is what produced the
`memory:$…` text above.

## Tried and refuted

These are the hypotheses that already cost a session each. Do not re-open one
without new evidence.

- **The parked worker on semaphore handle `0x205` is the task pool, unsignalled.**
  Refuted end to end. Factory `0x55E8858` builds a minidump controller:
  `LoadLibraryW("dbghelp.dll")` + `GetProcAddress("MiniDumpWriteDump")`,
  `LoadLibraryW("rpcrt4.dll")` + `GetProcAddress("UuidCreate")`,
  `SetUnhandledExceptionFilter`, and a job block whose exception code is
  `0xC000000D`. Both `CreateSemaphoreW(NULL, 0, 1, NULL)` results are that worker's
  kick (`+0x118`) and completion (`+0x120`); the kick is released only from the fault
  paths (`0x55E904F`, `0x55E9349`, `0x55E945D`) and the submission is skipped entirely
  when the dump thread was never created (`0x55E9005`). Zero releases in sixty
  seconds is the design working. (run21, run22)

- **`0x1784D0` is a wake wrapper.** It is `mov edx, 0xFFFFFFFF; jmp [WaitForSingleObject]`
  — a `WaitForSingleObject(handle, INFINITE)` thunk with no `.pdata` entry, which is
  why reading it through a function table fails. Its one live use is the object-lock
  park inside the frame submitter (`0x509B6F6`: `lock xadd [obj+0x48], 0x80000000`,
  then wait on `[obj+0x50]`). (run22)

- **`+0xCB` is a reference count that leaks.** Refuted from both ends: `dec byte
  [record+0xCB]` in `0x4E53880` is the only writer after creation, every creator
  stores zero there as the top of a dword (`0x258D802 mov dword [rdi+0xC9], eax` with
  `eax` zeroed; `0x1D07D00 mov dword [rbx+r15+0xC8], eax`), and nothing in 100 MB of
  `.text` increments it — three independent scans, and all 115 entries measured 0.
  A record born with 0 means "nothing pending", so `0x4E546D0`'s skip is correct. The
  mechanism that survives is that a completion which never runs is never retried: the
  child's bit in `[container+0xA0]` is set *before* the release. (run22)

- **A fault at `host pc 0x0` is an instruction the host cannot implement.**
  Refuted: it was the emulator's break path calling a frame pointer this loader
  never installed (`Pointers.SynchronousExceptionHandler`). With the handler in
  place the same stop names itself — `guest exception signal 5 trap 3 code 0x80 at
  rip 0x142482453`, the title's own `int3` at rva `0x2482452`, its fail-fast for an
  unexpected HRESULT. The `clzero` reading of the previous stop (`0x4E8AA70`) was
  the same mistake one layer down: the run never stops in that loop. (run221,
  run222)

- **`clzero` support has to be assumed on this host.** Refuted as an assumption:
  the loader reads `DCZID_EL0` and sets the emulator's flag from it. On this device
  it reports `0x4` — a 64-byte zero block, permitted — so the flag is genuinely on
  and matches the 64-byte line size the loader already declares. (run222)

- **The texture registry at `0x1475DDBE8` is empty, so the packer's argument is
  null.** Refuted by fixing the loader's own diagnostic: the structure IS
  `0x1475DDBE8`, and the qword at `+0` (a pointer to `0x1461E0528`) was being
  dereferenced instead. Read correctly the registry holds one entry in bucket 1
  from the constructor at `0x5A387A0` onwards, and it never feeds the packer's
  argument (`[1475EAC68]`). (run170, run173)

- **The packer's argument comes from a missing object class.** Refuted: the hash
  resolution for `0x0521E36B36FFACF9` failed because the resource size we
  answered at device slot 108 was zero, so the title's allocator at `0x2474690`
  returned null. Answering the real size (`D3DResourceBytes`, rounded to 64 KiB)
  cleared the stop. That zero was four frames from the assert. (run181, run182)

- **`GetTimestampFrequency` returning nothing is harmless.** It is not: the caller
  divides by it, so a zero answer is a divide by zero. Slot 18 answers 1e9 ticks
  per second. (run181)

- **Device slot 57 only needs a success code.** Refuted: the title calls what it
  is given. It now receives a real `d3d12.PipelineState` holding a byte copy of
  the stream description, and the interface id it asks for is
  `ID3D12PipelineState` (`f3305a76-24f6-4f6a-a828-ace948622445`). (run183)

- **The lookup ring names the block that faulted.** Refuted: `FindBlock` is also
  called by the exit-link path to pre-resolve a branch target, so its entries
  include blocks that never executed. A probe on the address it named
  (`0x4E8AA10`) never fires. (run206)

- **A null interface query or an out-of-range vtable slot is the null call.**
  Refuted by construction, not by argument: the interface query returns a poisoned
  substitute object and every object's vtable is filled to the end of its page, so
  both would be named. Neither fires. (run189, run192)

- **The compile path is at fault.** Refuted by the diagnostic build: no compile
  failed (`Core.cpp:929` never fired), no compile produced a zero entry point, and
  no exit link was patched to zero (`JIT.cpp` never fired). Whatever jumps to
  address zero, FEXCore did not build it. (run200-run204)

- **The ten unimplemented slots are producing false successes.** Refuted: the
  generic fallback answers `E_NOTIMPL` (`0x80004001`) unless `GDK_D3D_EXPLORE` is
  set, and `QueryApiImpl` already returns a real object. They are naming work, not
  a null source. (run207)

- **The packaging proof needs two processes.** Refuted: the title runs inside the
  app's own process. `libvictoryloader.so` is a `DT_NEEDED` of
  `libvictory_android.so`, both live in `lib/arm64-v8a/` of the APK, and the
  title's guest calls appear in the app's logcat at 1.78–1.85 M per run with the
  host's swap chain presenting underneath them.

- **An app can reach a loopback service without asking for it.** Refuted: without
  `android.permission.INTERNET` the loader's `socket()` fails, the content source
  answers `GetFileAttributesW("G:/appdata0.rpf") -> not found`, the title exits 3,
  and the file service logs no request at all. Declaring the permission is the
  whole fix; `connect: dst=[127.0.0.1]:7002` then appears in the platform's own
  networking log.

- **Diagnostic dumps are free.** Refuted twice over. The exploratory byte dump in
  `IDStorageQueue` slot 3 read guest memory through `source`, `source+file_offset`
  and a table those pointed at, with no check that any of it was mapped — on the
  phone that is a host `SIGSEGV` at `loader.cpp:8425` (host pc `0x6f3143bd1c`,
  resolved through the unstripped library), reported as "the fault happened inside
  this loader while answering IDStorageQueue!#3". The probe survived it only
  because its stack happened to hold a plausible address. The dump is gone; the
  arm prints fields, never the bytes they point at. **Rule: a dump that reads guest
  memory checks the range first.**

- **A line printed just before `_exit` reaches the log.** Refuted: `stdout` is a
  pipe drained by a thread, and `_exit` takes the unread bytes with it. That is why
  the first app run reported `the loader returned code=1` and nothing else, and why
  the fault at 40,193 calls printed no reason at all. Every exit now goes through
  `LoaderExit`, which flushes and waits for a marker; the same stop then read
  `guest exception signal 5 trap 3 code 0x80 at rip 0x142237179`.

- **`victory_loader_start`'s argument count is the host's.** Refuted: the loader
  counts its own name, and its copy loop read one entry past the array, so the run
  died inside `strncmp` before the first `printf`. The library entry point passes
  `argc + 2` and copies every argument the host supplies.

- **A guest call that is not in the log was never made.** Refuted: `Dispatch`
  prints a call line only for its first three occurrences per thread
  (`times <= 3`), so an import on its thousandth call is silent. `strncmp` was
  called at the trap and had no line for exactly that reason; the conclusion
  drawn from its absence — that the trap came from somewhere else — was wrong.

- **An address inside the stub region is one of the loader's data structures.**
  It is an IAT stub, and its first bytes prove it:
  `65 4C 8B 1C 25 30 00 00 00` is `mov r11, gs:[30h]`, this loader's own
  argument-parking sequence. `StubBase + 565 * 40` is import 565, named by
  `Imports[(held - StubBase) / 40]`. Read the bytes, not the address.

- **The container's `+0x50` closure holds the release, and the driver's wake call
  takes it.** Refuted by reading the registrar (section 21): `0x1D674F0` puts
  `0x21C3B60` into the *key record* it publishes through `0x1C86590` (stored at
  `+0x78`), and `0x5C8E2C0` copies the **caller's** descriptor — invoke `0x21B8F00` —
  into `+0x50` (`0x5C8E2F6`). The futex wait's wake call is `0x1784D0([slot+0x70])`
  (`0x258DB9D`), the event, not `+0x50`. Both corrections are recorded in section 21
  and the earlier reading is kept in sections 16 and 18.

- **`0x21b8f00` is the operation's completion callback.** Refuted by its body: it is
  a `jmp` to `0x59965B0`, a one-shot CRT initialiser (per-thread flag query, a
  once-guard byte at rva `0x7453ED4`, a hash-keyed lookup, and `_onexit` registration
  against the static table at rva `0x71275C0`). It never reads `rcx`, so it cannot
  touch the container, the count at `+0x68` or the event at `+0x70`. Section 21.

- **The failing description's empty tail means the title asked for a state with no
  render targets.** Refuted by comparing it with the working fixture (section 21): the
  zeros at `+0x68`..`+0x10F` and `+0x1C8`..`+0x247` are the gaps between two six-entry
  arrays of `{pointer, length}` pairs, and the object carries a root-signature pointer,
  three heap pointers and a 48-byte id that is byte-identical across runs. It is a
  program table, not a pipeline description with missing state; the host's offsets are
  not the bug.

- **The structure the title validates after slot 4 can be read off the stack at
  the trap.** Refuted by trying it: the 32 bytes dumped from `rdx` at the trap
  were copied into the buffer slot 4 is given (`run251`, `run252`), and the run
  still stops at the same `int3`, at 1,758,185 calls. The dump is the *failing*
  branch's cipher, built after the comparison that rejected, not the value a
  passing comparison would leave behind. The refuted answer has been removed.

- **A 584-byte subobject stream is what the host mis-walks as a description.**
  Refuted by the loader's own capture lines (run 8, build `20261203T012744Z`): all
  2,689 calls at `0x24800DB` print `a description, 584 bytes`, not `a
  size-and-pointer stream`; the only streams are 14 of 688 bytes. The failing state
  is a slot-57 description, and the new kind byte names it `kind=Description`. The
  length ambiguity is real in the code and nothing reaches it. Section 19.

- **A break planted in the image can be stepped over.** Refuted: `int3` written
  over a rva traps correctly and the handler can report it, but returning with
  the rip one byte on faults at that same address (`signal 11` at
  `0x143dda561`, `run249`) — FEXCore has no block entry there, so a planted
  break silences the run rather than stepping over it. Intra-block flow cannot be
  sampled that way without touching FEXCore.

- **The container's 115 records are a work queue whose jobs are never drained.**
  Refuted statically and on the device. The 115 are the container's per-frame
  **view** (`+0x88`, u16 count `+0x90`, cap `+0x92`), rebuilt each tick by
  `0x143BB0` from the persistent registry at `+0x38/+0x3C/+0x40`; the registry
  holds **249** static registrations that the container's own constructor table
  `0x5B41260` creates through the dispatcher `0x1C86590` and the factory
  `0x258D750` before `0x5BF0B10` returns. Run 201, build `20261203T082309Z`,
  60 s: registry 316/249, view 115/128, first three view entries owned by the
  container at index 0/1/2 with `+0xF4 = 3` and hashes `0xdee174be`/`0xfa8f43c2`/
  `0xb98e8778` — the first three table entries. Nothing drains a view; the
  consumer `0x4E53470` is a per-frame collector.

- **The container's records were meant to be in the per-frame walk `0x146DE0`.**
  Refuted by the vtables. `0x146DE0` occurs once in `.rdata`, at `0x6186860` =
  ctx vtable `0x61867F0` + 0x70; the container's vtable `0x6186300` slot 14 is
  the base `0x144140`. The two are siblings over the same base constructor
  `0x1C8F8B0` (name hashes ctx `0xA6D1346C`, container `0xAC407EB2`), and the
  walk's own tail drops into `0x144140` at `0x1470D1`. The walk was never a
  destination for the container's registry.

- **No record-class site writes a literal 0 to `+0xF4`.** Refuted: the
  completion `0x149F59` writes `mov byte [rax+0xF4], 0` on the finished record
  (`rax = [r12+0x40][[r12+0x3C]-1]`) and then dispatches hash `0x12C8A67A`. The
  class-constrained scan that produced the negative never reached it. `+0xF4` is
  a flags byte: bit 0 cleared by the walk (`0x1470AA`, `3→2`), bit 1 ORed at
  `0x1448DD6`, bit 2 toggled at `0x1445CD0`, masked by `0x1445D6E`, zeroed by the
  completion.

- **The dump of the container's payload-block array reading zero is a fact about
  the title.** Refuted as evidence: no read *after* creation can show it. Run
  201's creation trap at `0x21B8A5D` — the instruction after the factory returns —
  already reads 316/249 in all three arrays, because the registration table runs
  inside `0x5BF0B10`. A zeroed array means the dump predates that table (it was
  taken inside the constructor) or named a different object, and the dump does not
  record which. It is evidence of neither; the run-201 read is evidence of the
  registry.

## 27. The park is a global freeze, the pad loop was a four-byte store, and the title's words are `XblInitialize` (2026-12-04, 07:52 UTC)

**Cold start here.** Builds `20261204T072620Z` (width), `074115Z` (+ `?xsputn`), `074658Z` (+ eager flush).
Runs window52–57. Device restored after every run (`loader.env` md5 `b5baf1db…`, `launcher.properties`
md5 `0f94a8fa…`).

**The parked state is one instant, not one thread.** window52 (build `072110Z`, 180 s): every one of the
16 sampled guest threads stops advancing at the same 30 s dump and none moves for the remaining 150 s,
while the host presents at 60.8 fps. The main thread freezes with 159,311 dispatches inside **1,277
INFINITE waits on fd 801 from rva `0x258dba6`**; the pad-loop thread freezes mid-pad at 3,715,587 `?sputc`
calls; the pool threads freeze idle at the dispatch `0x221c3c2`. Read this against §26's correction: the
wait count is frozen *because* the thread is inside one wait it never leaves, and the `rip stale:` flag on
every line (frame `#68`, dispatch `#67`) says the RIP column was never re-synced. A freeze shared by every
thread at one timestamp is a lost wakeup, not sixteen coincidences.

**The 90 % core was `_Width`.** `operator<<(ostream&, const char*)` pads to the stream's `_Width`, an
eight-byte `streamsize` at `ios+0x28`; the loader initialised it with `Put32`, so the high half held the
stack and the pad count was 2^32 or more. `Put64(ios+0x20, 6)` and `Put64(ios+0x28, 0)` at both
`basic_ios::init` sites fix the state the CRT would have set. Measured with two columns: `?sputc` dispatch
records **36,910,668 (window51) and 3,715,587 (window52) → zero in windows 53, 54, 55**, and the sink
independently reports zero characters in all three. The park did not move in three runs (53 parked, 54
parked, 55 rendered, 51,807 lists); that is 2 of 3 against 6 of 8 before, which is nothing at this sample
size, and the brief called it in advance as a confound and a possible cure at once.

**The message was behind the padding, not in it.** With the width at zero the body write is reached, and
the body write is the virtual `MSVCP140!?xsputn@?$basic_streambuf@…`, which the loader did not answer at
all — the default zero means "nothing written" and tells the stream the write failed. With it captured
(`074115Z`) and the first 8 KiB of title text flushed eagerly (`074658Z`, because a 13-character message
never fills a 64 KiB block and the kill at the end of a run throws a lazy buffer away), the title's own log
contains exactly: **`XblInitialize`**. Thirteen characters, no newline, for the whole run — and window52's
3,671,040 bytes of sunk text were `0x20` padding for them. The title is in GDK service startup, not in its
render loop.

**A false success on the frame path, now named.** §21 asks who hands a program table where a description
belongs; tonight names the answer's mechanism. Caller rva `0x24800db` is device vtable slot 67 → loader
`case 67` → `pipeline_from_source`: a graphics pipeline state from a 584-byte description. Three records
agree on the identity (dispatch `#67` return `0x1424800db`, 4,812 calls on one thread; the loader's `a
584-byte description from 0x1424800db`; the host's sniff of the same bytes). The host refuses it —
`word0=0xd0e88000`, vertex `0x65e7466338+388`, pixel `0x65e74664bc+18`, DXIL container parse code `-4` —
and `pipeline_from_source` **returns `S_OK` anyway**, because it ignores `VictoryLoaderPipelineKind`'s
answer and the stub object exists. The gap list below says none of the frame-path gaps is a false success;
this one is, and it is the smallest rule-keeping change available.

**New instrument.** Every stall-dump line now carries `| host S:do_nanosleep` / `S:futex_wait_queue_me`,
read from `/proc/self/task/<tid>/wchan` **inside the process**; the shell cannot read that entry for
another uid (SELinux), which is why it has to live in the sampler. That column is the one that separates
our own 200 µs poll from a host lock inside the frozen instant, and one parked run with it is the next
measurement.

**The parked state's mechanism, named (09:05 UTC, build `085126Z`).** `d3d.Lock` is the lock the pool
threads queue on — seven of them in `S:futex_wait_queue`, the word read as **2** (locked with waiters, so
a holder, not a lost wakeup). The holder is a guest thread inside `d3d12.Resource` slot 8
(`loader.cpp:6534`) whose kernel state is **`S:sigsuspend`**: FEXCore has parked it while the guard is
alive, and every thread that needs the lock waits for a thread that only a signal can resume. That
handler is the title's busiest path (82,809 dispatches in 180 s) and used to do guest reads, an
allocation, a 0x6C8 copy and a periodic `printf`/`fflush` inside the lock; the critical section now covers
the map write only. Four runs after the change: 3 rendering and 1 parked, with **zero `d3d.Lock` futex
waiters in all four, including the parked one**, against seven sampled thirty-six times before. The park
that remains is the other failure and it is now alone: no lock held, every thread in our own 200 µs poll or
a FEXCore signal park, the main thread at 159,000 dispatches waiting on fd 801 from `0x258dba6` — a
completion that never arrives rather than a lock that never opens.

## 28. The null store is the title's own report destructor, and the report is named `XblInitialize` (2026-12-04, 10:57 UTC)

Section 27 left the fault at rva `0x55ea74d` as "a null dereference in the title". It is more specific
than that, and the specificity matters: the fault is inside a **destructor**, it is destroying an object
that carries the literal string `XblInitialize`, and the title writes that same string to its own log one
millisecond earlier.

### What the routine at `0x55ea720` is

```
1455ea720: pushq %rbx; subq $0x20,%rsp
1455ea726: testb $0x1,0x70(%rcx)
1455ea72a: leaq 0x95863f(%rip),%rax        # 0x145f42d70   <- a vtable, installed at (%rcx)
1455ea731: movq %rax,(%rcx)
1455ea737: je   0x1455ea747
1455ea739: movq 0x18(%rcx),%rcx; xorl %edx,%edx; movq (%rcx),%rcx
1455ea742: callq 0x145613720              <- a release through member +0x18, gated by bit 0 of +0x70
1455ea747: movq 0x18(%rbx),%rax; xorl %ecx,%ecx; movq %rcx,(%rax)   <- faults: [rbx+0x18] is null
1455ea750: movq 0x38(%rbx),%rax; movq %rcx,(%rax)   <- 8-byte write
1455ea757: movq 0x50(%rbx),%rax; movl %ecx,(%rax)   <- 4-byte write
1455ea75d: movq 0x20(%rbx),%rax; movq %rcx,(%rax)   <- 8-byte write
1455ea764: movq 0x40(%rbx),%rax; movq %rcx,(%rax)   <- 8-byte write
1455ea76b: movq 0x58(%rbx),%rax; movl %ecx,(%rax)   <- 4-byte write
1455ea771: andl $-0x2,0x70(%rbx); movq %rcx,0x68(%rbx)
```

It installs a vtable, conditionally releases one member, then writes zero through six member pointers,
four as 8-byte stores and two as 4-byte, and clears the flag bit it read at entry. The mixed widths say
the six members are not one kind of object, so the six writes are **six member resets**, not one
repeated operation; the gated release and the flag are the shape of a teardown that also updates state.
A destructor run on an object whose members were never assigned therefore faults at the first reset, which
is what the run shows.

### The object, and why `XblInitialize` is the answer

The caller is known exactly: the fault report says `the call arrived from 0x1455ea2ba, inside the function
at 0x1455ea1b0`, and `0x55ea2b5` is in the list of direct calls to `0x55ea720` found by a rel32 scan of
`.text` (22 call sites, 0x55ea2b5 through 0x5f3cbb5). That function begins:

```
1455ea1d4: testq %rcx,%rcx
1455ea1d7: jne   0x1455ea1e3
1455ea1d9: movl  $0x80070057,%eax      # E_INVALIDARG, returned when its pointer argument is null
1455ea1e3: callq 0x1455f6360
1455ea20c: callq 0x145614340; movq %rax,%rbx
1455ea214: leaq 0x38(%rax),%rcx
1455ea218: leaq 0x11a3891(%rip),%rdx   # 0x14678dab0
1455ea21f: callq 0x141b332b0           # string assign into object +0x38
1455ea28e: leaq 0x958b5b(%rip),%rax    # 0x145f42df0   <- sibling vtable, onto a stack record at rsp+0x78
1455ea295: movq %rax,0x78(%rsp,%rcx)
```

The literal at rva `0x678dab0` is **`XblInitialize`** — the same thirteen bytes the title writes to its own
log and the only thing it ever writes there. So the object being destroyed is the title's failure report
for an `XblInitialize` that did not succeed, and its member `+0x38` holds that name.

The runtime confirms the mechanism without needing a register: the fault report reads **`signal 11 at
address 0x0`**, and the faulting instruction is the *store* at `0x55ea74d`, not the load at `0x55ea747`.
The load read a valid object and found null in `+0x18`; the store then wrote to address zero.

### The order of events, from window91

```
05:53:43.881  XblInitializeloader: the title's own log goes to .../title-text.log
05:53:43.882  loader: signal 11 at address 0x0 ... guest rip 0x1455ea74d
05:53:43.882  loader: null store at rva 0x55ea74d: rbx 0x0 ...
```

One millisecond apart in the same log: the title writes `XblInitialize`, then faults in the destructor of
the report that carries that string. The obvious next sentence — that the crash is why the frames stop —
is **refuted by the runs that followed**, and it is worth recording the refutation in the shape it happened,
because the first reading of window91 was exactly that story.

**Five consecutive runs all take the fault, and one of them keeps building lists for at least nine seconds
afterwards.** window92 faults at `05:57:03.528`; its own render reports then read `lists=1,239` at
`05:57:07.488` and `lists=2,674` at `05:57:12.500`. window95 faults at `06:07:01.601` having just reported
`lists=325 ran=324`, and it is the only one of the five whose drain still holds lists at the end. So the
null store is present in both states, in every run measured, and it does not stop the list builder.

That places it in the same column as everything else excluded tonight: the twelve mounts and 2 MB of reads,
the zero `XInput` calls, the byte-identical poll counts, and the input doors. **The six hypotheses that each
looked like the gate are now six things that are the same in both states.** What window91 actually shows is
that the title logs `XblInitialize` and then faults in its report destructor on the way into a build it does
not finish — sequence, not cause.

What stays open is the origin: the interface slot the title's own dispatcher at `0x1B332B0` reads out of
`[object+offset+0x48]`, whose construction stops at `+0x90` on this port. That is upstream of both the
failed `XblInitialize` and the null member, and no instrument has yet been pointed at the construction that
stops.

### The register readout was an instrument fault, and is labelled one

The dump printed `rbx 0x0`, which cannot be the faulting state: the load at `0x55ea747` succeeded, so
`rbx` was a valid object pointer at that instruction. FEX keeps guest registers in host registers and
writes them back to the frame at block boundaries, so `CurrentFrame->State.gregs` is stale at an
arbitrary fault. The correct read is the one FEX itself uses before delivering a guest signal,
`SignalDelegator::RestoreThreadState(thread, ucontext, type)`
(`Source/Tools/LinuxEmulation/LinuxSyscalls/SignalDelegator.cpp:201`); it was not built tonight. The
fault address being `0x0` while the faulting instruction is the store is what makes this an instrument
fault rather than a finding, and the dump line stays in the log labelled as a stale copy until the
reconstruct is in.

### The guest hot-rva profile, rebuilt, now readable

The first version aggregated buckets itself and printed seven addresses sampled once each, which could not
show a hot address when one existed. Rebuilt on `CollectTop(hot, 12, SampleImage)` — the collector that
produced 2,835 samples at one rva in window47 — it answers, and its answer is that **the guest is not in
image code at all**:

```
loader: rip thread 1     samples=199 distinct=15 running=7%  longest-run=172
loader: rip thread 4243  samples=196 distinct=2  running=8%  longest-run=196
loader: guest hot rvas 0x46a97b0=1 0x5dd96b0=1 0x5d48ec0=1 0x5ad45c0=1 0x5cea330=1 0x5aadc50=1 ...
```

`longest-run=195` of 195 samples means each thread's sampled pc never left one address for the whole run;
`distinct=2` means two buckets were seen, not a distribution; and the image-only top list holds eight
addresses with one sample each out of roughly 2,300 samples taken. The samples are landing in stubs, not
in the image — which is what section 27's park census says in another currency.

### The park census, named per waiter (window88, a parked run)

- main thread: `Sleep` **86,933** calls, last from rva `0x23cef51`, waiting on fd 153 — an
  auto-reset event made by `CreateSemaphore` from rva `0x166245a` — with **`0 releases`**, host state
  `__arm64_sys_nanosleep`.
- twelve worker threads: `WaitForSingleObject` 1 to 136 calls each, timeout `INFINITE`, on fds 517-529,
  every one **`0 releases`**, every one created by `CreateEventW` from rva `0x1ad0e0f`.
- thread 4243 additionally waits on fd 517, made by `CreateSemaphore` from rva `0x55e8880` — the same
  code neighbourhood as the destructor in this section, which is a lead, not a finding.
- **no `d3d.Lock` waiter anywhere in the run** (`grep -c d3d.Lock` = 0), so the shrink in section 27
  still holds in a parked run.

Four runs today (window88-91) all parked, against one in seven before. That is a change in frequency,
recorded and not explained: the sampling variable was set in two of the four and absent in the other two,
so it is not the sampler, and nothing else about the tree differs from the runs that rendered.

### Two builds died at the compiler on the way here

Replacing the profile block deleted the `distinct`/`order` computation that sat between the old report
line and its sort, and the first repair declared `order` as a C array where the sort wants a vector. Both
were caught by the build gate, neither reached the device, and both were restored in place. This is the
third time that region has been damaged by an anchor that spanned more code than the author read; the
lesson is unchanged and unlearned: an anchor must be the whole thing being replaced and nothing else.

## Known gaps on the frame path

Methods the title calls that are answered, but not implemented, in the order they
are reached. None of them is a false success today.

| where | what the caller wants |
|---|---|
| `d3d12.Device` 61, from `0x1412B9818` | a creation with two arguments and no out-parameter visible; returns `E_NOTIMPL` |
| `d3d12.Device` 62, from `0x14247FE6D` | called from a function that formats a large stack description (`0x32080` bytes reserved) |
| `d3d12.Device` 67, from `0x1424800DB` | reachable from the same description-building family |
| `d3d12.Device` 86, from `0x142479A8D` | reachable from the same description-building family |
| `xgameruntime.QueryApiImpl` 4, from rva `0x55DEAF4` | **the current stop**: vtable `+0x20`, called with a count, a pointer and an out pointer; three distinct argument shapes seen (`0x20`, `0x100`, `0`), so each call names its own answer. `E_NOTIMPL` leads to the title's fail-fast at rva `0x3DDA76B` |
| `CoCreateInstance`, from `0x1443AEA70` | MMDeviceEnumerator (`IMMDeviceEnumerator`): Core Audio device enumeration has no backing yet, and the status word is dereferenced |
| `d3d12.Fence` 12 (`+0x60`), from `0x144FB0AEC` | returns an object the caller dereferences (`0x4FB0B03`), and takes a context structure `{0, 0x14010A330, 0, 0}`; named only as far as the call shape goes |

- **`0x1478F6280` is a shader-cache descriptor table.** It is 64 staging buffers
  of `0x18` bytes (base, size, offset, flag). The first watch, armed late at the
  root-signature serializer, caught no store in the page before the stop
  (run132) — that is how the cache model survived a session. Re-armed on every
  import, the watch caught 49 stores across the table and its header — the size,
  offset, flag and base fields the dump reads — ending with slot 0's base being
  cleared at rva `0x49153` (run133). The same run copies 4 KiB out of the image
  into a fresh buffer, `memcpy(0x1478d5e00, 0x14688e110, 0x1000, 0x1000)`, which
  is what a staging buffer is for.

- **The fault is a page-mapping problem.** It is a deliberate trap. The stop
  reports `signal 11 at address 0x0` and prints
  `trap byte at 0x140003bf4 (behind the reported rip)`; the unwind starts at the
  release path, not at a load or store. The image page was readable all run — the
  same run copies `0x1000` bytes from `0x14688e110` successfully.

- **The section scan's match on `0x40000040` is the bug.** `0x40000040` is
  `IMAGE_SCN_MEM_READ | IMAGE_SCN_CNT_INITIALIZED_DATA`: the ordinary
  characteristic of read-only initialized data. Matching it classifies
  `.data`/`.rdata` for mapping and corrupts nothing; the image reports 10
  sections mapped and the stop is a trap, not a bad read. (No log line prints the
  filter — this is source-level, from the session.)

- **A `RestoreRIPFromHostPC` answer is the trap address.** It is the guest
  address of the thunk or jump body that was executing, not the trap address. The
  trap byte is often behind the reported RIP (`0x140003bf4` vs `0x140003bf5`
  here), and a jump thunk forwards. Read `loader: trap byte at …` before naming
  the faulting instruction. This was learned, forgotten and re-learned three
  times; the trap-site report exists because of it (`Probe/loader.cpp`,
  `OnSignal`/`ReportTrapSite`).

- **`size 0x7fffffff` is a usable length.** It is `INT_MAX`. The description's
  second field is `573936230656391364`, and `atoi` overflows a 32-bit long on it
  (traced: `trace: . atoi(0x…, …) = 0x7fffffff`); the record's size field holds
  that same saturated value. By the session's reading, the reader takes its own
  `0x400` from the stream header and allocates `0x400 + 0xD18`, so nothing ever
  asked for a 2 GB staging buffer.

- **The release frees a heap block.** The base it frees,
  `0x14688E110`, is `0x688E110` into the mapped image. The record says "owned"
  about static image data, which is the whole anomaly.

- **The owned flag is set by a store somewhere.** Refuted. No store exists: the
  parser at `0x28C7780` computes the byte with `setne bpl` from `atoi` of the
  record's third field and writes it at `0x28C785E`. Two exact-address watches at
  `0x1478F6290` (`GDK_WATCH_AT`) caught zero stores (run135, run136) for exactly
  that reason — the read the release does (`cmp byte [rsi+0x10],1`) is of a value
  that was computed in the parser, never assigned later.

- **The record's numeric fields saturate `atoi`.** Overturned in run138. The item
  above that says `size 0x7fffffff` is what `atoi` returns for
  `573936230656391364` was measuring *this loader's* `atoi`, which clamped. MSVC's
  wraps: `573936230656391364 & 0xFFFFFFFF = 14532` (`0x38C4`, a plausible shader
  block) and `574217722812956672 & 0xFFFFFFFF = 0` (not owned). Both readings are
  kept here because the clamped one is what three sessions were spent on.

- **The record in memory is `memory:$<addr>,<a>,<b>:`, and its fields are 64-bit
  wide on purpose.** Yes, and the heap bytes prove it: the string at
  `0x6973FCE940` is `memory:$000000014688E110,573936230656391364,574217722812956672:`
  (dumped around the `%p` parse, run136). The writer's format is
  `memory:$%p,%d,%d:%08x` at rva `0x6778DBA`; the reader's is `atoi`. `%d` fields
  this wide mean the writer's varargs carry more than 32 bits, so the reader must
  truncate — which is what MSVC's `atoi` does.

- **The texture computer has to convert texels for the title to proceed.**
  Refuted for this stop, and it matters: with slot 8 answering `S_OK` and copying
  nothing, the title ran 2,636 further calls (`run142.log`, 96,154 vs 93,518). So
  nothing on this path validates the converted pixels yet. The gap is real and
  will surface the first time a texture is sampled — do not read the passing stop
  as "the library works".

- **The texture work is done because the interface exists.** It is not. What
  exists: the object, its creation from a description, the swizzle-mode
  suggestion answering linear, and a slot 8 that returns `S_OK` without touching
  memory. What is missing: the tile layout for any non-linear mode, and any
  conversion at all. Because this loader also answers the swizzle suggestion, it
  can choose linear and stay self-consistent — that choice has to be honoured by
  whatever reads the texture later, and that is the open end.

- **The stream factory's name table is a family of schemes.** Refuted. The
  prefixes at `0x6788897`–`0x6788B34` are `t:`, `\??\T:`, `\?\T:`, `/?/T:`,
  `R:`, `g:` — a path classifier. Slot 10 takes a *description*, not a name, and
  the one name in it is the device (`fiDeviceDirectStorage`). Implementing the
  queue once serves every call.

- **Answering IUnknown for every object kind is safe.** Refuted by a 40,924-call
  crash in `run144.log`: the generic handler treated
  `xgameruntime.QueryApiImpl!#4` as `SetPrivateData`, took the "size" from
  argument 2 — a pointer, `0x7958265AE8` — and tried to allocate it inside the
  loader. The private-data methods are now answered only for the `IDStorage*`
  interfaces this loader defines itself, and a declared size above 1 MiB is
  rejected. A number's meaning belongs to the interface, not to the slot index.

- **The status array can answer "complete" for work that never happened.** True,
  and it is the current state: the queue stub enqueues nothing, so `IsComplete`
  returning true is consistent with a queue that holds no work. The moment the
  queue accepts a request for real, that answer has to come from the request's
  actual completion. Do not leave the two out of step — a title that reads a
  buffer the loader never filled fails late and somewhere else.

- **Answering IUnknown for every object kind is safe.** Refuted by a 40,924-call
  crash (`run144.log`): the generic handler treated `xgameruntime.QueryApiImpl!#4`
  as `SetPrivateData`, read a pointer as a size and tried to allocate it. Those
  methods are now answered only for the `IDStorage*` interfaces the loader defines,
  with a 1 MiB sanity cap. A number's meaning belongs to the interface, not to the
  slot index.

- **A status array that honestly answers "not complete" gives a named stop.**
  Refuted, and it cost a 7-minute run. With `IsComplete` returning zero over 42
  outstanding requests the title does not stop and does not trip the watchdog: the
  pump polls the status array, which is an import, so the silence timer never
  fires, and the run has to be killed (`run148.log`, exit 143, `42 outstanding`
  repeated). `EnqueueRequest` is `void`, so the queue cannot refuse either. Until
  the queue performs its requests, the status array answers complete and prints
  the outstanding count — a documented lie that is visible in the log rather than
  an invisible hang.

- **The queue's request is a plain memory copy.** Refuted, and it cost a run: the
  destination length is `0x10000` while the stored size at `+0x30` is about a
  third of that, and copying the stored bytes raw ran the title into a fault at
  `0x66383F5CB0` after 103,322 calls (`run150.log`) — it read garbage. The copy is
  reverted; the fields are decoded and logged instead. `EnqueueRequest` needs a
  decoder for the archive's format before it can do anything but lie.

- **A guest polling a status can be caught by the silence watchdog.** False, and
  it is why the honest status answer hung for seven minutes: the poll is itself an
  import, so the timer never expires. There is now a poll counter instead — 20,000
  unchanged polls over outstanding work print the count and stop the run with
  `_exit(9)`.

- **The request's source is a data buffer, so the chunk can be read at
  `source + offset`.** Refuted from the run. `source` (the request's `+0x20`) is a
  small block whose first quadword is a pointer, and that pointer leads to an array
  of pointers at `0x28` stride:

  ```
  hle: 0 0x5f36b2e000: 00 80 8a 61 5f 00 00 00 00 00 ...   ; source: one pointer, then zeros
  hle: 2 0x5f618a8000: 90 d8 a5 d0 6d 00 00 00 b8 d8 a5 d0 6d 00 00 00 ...  ; +0x28 stride
  hle: 1 0x5f470ab7c0: 00 00 00 ...   ; source + file offset: zeros
  hle: 3 0x5f71e257c0: 00 00 00 ...   ; inner + file offset: zeros
  ```

  So the queue is handed a *file-like object* plus an offset, not the bytes, and
  the chunk data is neither at the object nor one dereference from it. The format
  could not be identified from these bytes, and it was not guessed.

- **The title maps its archives.** Nothing in the loader answers
  `CreateFileMapping*` or `MapViewOfFile*` — the only way the title has ever
  reached a file is the loader's own file layer (`FileRange`). Whatever object the
  queue is handed, the bytes have to come through that layer or through the
  object's own read method.

- **The packer fault is downstream of the unperformed loads.** Refuted. With the
  queue expanding every chunk, the title runs 12,790 calls further and stops at the
  same `0x140CC2937` with the same registers (`rax 0xfff`, `rcx = rsi = rdi = 0`).
  The null base is its own bug, and it is now the only thing between the title and
  whatever comes after the format packer.

- **The archive chunks are compressed with something exotic.** They are zlib: the
  two stored streams dumped from `G:\shaders.rpf` at `0x1057D7C0` and `0x10581D60`
  both begin `78 DA`, and `uncompress()` accepts every chunk in the run with the
  expanded length matching the destination exactly.

- **Slot 25's answer is what the packer trips over.** Refuted. The caller beside
  the packer stamps `0x1000` into its request and compares the answer's alignment
  against `0x1000`; answering `0x1000` instead of the loader's `0x10000` breaks
  `D3D12SerializeVersionedRootSignature` 20,000 calls *earlier* (`run157.log`,
  149,077 calls), so the 64 KiB answer is load-bearing and that comparison is about
  the caller's own request field.

- **The packer faults on bad data.** Refuted at the instruction level: its entry is
  `0x140CC284F: test rcx,rcx` / `je 0x140CC2936`, and `0x140CC2936` is the `int3`
  the report lands past. The packer asserts on a **null first argument**, so the
  caller passed null — a global it read (`[1475EAC68]`) held nothing. The data the
  loader expands is not implicated.

- **The run is nondeterministic at the guest's hand.** Refuted. The spread was the
  loader's own root-signature walker trusting guest counts, not the title
  scheduling differently: identical registers on every crashing run (`rax 0xdb`)
  were the giveaway that a condition flipped, not that memory was corrupted.

## Open questions, ranked

1. **Nothing is ever registered.** The loader now prints both bucket counts
   whenever they change, and across a whole run (`run169.log`, 168,177 calls) they
   are `0 in bucket 0, 0 in bucket 1` from startup to the fault — two lines, both
   at the moment the table appeared, and never again. So the packer fault is not a
   registry entry of the wrong shape: **the title never registers a texture at
   all**, and then looks one up with the bucket byte at `1`. The unit is therefore
   "which call should have registered, and why is that path not taken", not
   "answer the lookup".

   The earlier question stands behind it: The fault report now prints the two numbers
   it was asked for, and the answer is the *first* texture: `index 0 (second 0) in
   bucket 1` (`run168.log`, 168,320 calls). The registry's storage is static —
   `[1475DDBE8] = 0x1461E0528` at rva `0x5A387A0`, a table in `.data` — so entries
   are written through that pointer and xrefs cannot see them. The next step is to
   find the store into `0x1461E0528 + bucket*8 + index*8 + 0x10` and name the call
   that precedes it. The chain to the packer's
   null is now exact, from rva `0x5BFEA60`:

   ```
   0x5BFEA77  mov esi,[14A943928]        ; an index
   0x5BFEA89  movzx ecx, byte [1475DDBF0] ; a bucket
   0x5BFEA90  lea rax,[1475DDBE8]         ; the registry
   0x5BFEA97  cmp [rax+rcx*4+20h],esi     ; is that index in this bucket
   0x5BFEAA1  mov rdi,[rax+rsi*8+10h]     ; the entry
   0x5BFEAA6  lea rax,[rdi+8]
   0x5BFEAC8  cmove rax,rdi               ; rdi == 0 leaves rax == 0
   ```

   With `rdi = 0` the zero is stashed at `[1475EAC68]` and the packer asserts. So
   the question is what puts entries in the registry at `0x1475DDBE8`, and which
   creation path should have run for index `[14A943928]`. The registry is
   referenced from at least six places (`0x120157`, `0x19F4E96`, `0x1E0FC30`,
   `0x22434C9`, `0x231EB96`), so it is a shared pool rather than a local table.
2. **Is the entry missing because a load never completed, or because a creation was
   answered by a stub?** Both are plausible now that the queue performs real work;
   the index and bucket say which creation the title thinks it made.
3. **Does anything validate the expanded pages?** Still no: nothing samples a
   texture yet.

## Next three steps

1. **Who hands a program table where a description belongs (section 21).** The failing
   584-byte object is twelve `{pointer, length}` pairs with a root-signature pointer at
   `+0x00`; the host is right to refuse it. The next read is the site that fills the
   host's description slot — the `pipeline_from_source` path (`0x24800DB`) and slot 57
   (`0x2479A8D`) — and what it does with the title's object before handing it over.
   The marker is that `+0x00` root signature pointer: a real description has 0 there.
   Every capture so far is this table (24,225 at slot 57, 2,689 at
   `pipeline_from_source`), so the question is not "which description" but "why is the
   table what arrives".
2. **The completion is the context vtable, not the slot's `+0x50` (section 21).** The
   futex wait calls `[[context]+0x20](context, key, 1)` and `[[context]+0x28](context,
   key)` either side of the `+0x50` call, and the key record at `+0x78` carries the
   release `0x21C3B60` (`lock xadd [obj+0x68], -1`). Read those two vtable slots next:
   one of them is what should decrement the count. Section 24 shows the submit driver
   incrementing `+0x48` and the submit path incrementing `+0x608` with no decrement in
   either, so the clear has to come from the completion path the empty `+0x0C` gates off.
3. **The submit parks on its own in-flight counter; the completion that would retire it
   is a guest task object (sections 24, 25).** Answered on builds `20261203T053810Z`,
   `20261203T054458Z` (run22, run23). The object `0x509B3E0` walks is the container
   itself — vtable `0x6186300`, devirtualised slot `+0x38` = `0x509B9B0` at `0x509B432`
   — so `[+0x88]` × `word [+0x90]` is the 115-entry list, and the filter is innocent
   (all 115 read `+0xE0 = 0`, `+0xE4 = 0`, `+0xE1 = 1`, `+0xE2 = 0`, `+0xE8 = 0`,
   `+0xF7 = 0`, `+0xCB = 0`, `+0xCC = 0`). Measured gates: `+0x1C = 0`, `+0xB0 = 125`,
   **`+0x48 = 1`**, `+0x90 = 115`. `+0x48 = 1` is the answer: `0x509B40C jne 0x509B6E4`
   takes the wait path and `0x509B6F6` blocks on `WaitForSingleObject([container+0x50],
   INFINITE)`, so the push loop never runs. The counter is retired by the deferred
   completion: `0x258D740 mov rcx,[rcx]; jmp 0x500A0F0`, whose tail is
   `lock xadd [obj+0x48], -1` (`0x500A237`) and, when the old value was `0x80000001`,
   `mov rcx,[obj+0x50]; jmp 0x5930` — the `SetEvent` thunk. So the event the submit
   waits on *is* the one the completion sets, and there is one break, not two.
   `0x500A0F0` also arms `+0xCB = [+0xC9]` and `+0xCC = [+0xC9] - [+0xCA]` at
   `0x500A164`/`0x500A175` — the only writer of those bytes, which is why no `inc`
   exists anywhere. **The next read:** the queue is `0x548C0`'s lock-free push into
   `[0x764A8F0]`, the consumer is `0x256FA70` (zero static callers) because it is the
   **first word of a task object** built at `0x55AD83F`, so the dispatch is `call [obj]`.
   **Measured (build `20261203T055532Z`, `GDK_TRAP_ENTRY=1`):** the completion
   `0x500A0F0` runs **3 times**, last from `0x142E9E`; the task run entry `0x256FA70`
   runs **0 times**. So the queue/run-entry model is a red herring for this stop, and
   the completion is reached by a frame tick: `0x142E90` → `call 0x142EF0` (which does
   `lock inc dword [rcx+0x48]`) → tail jump into `0x500A0F0`, which decrements the same
   counter. **Three completions is three frames** — the title ran about three frame
   ticks and stopped, which is the same fact as 111 records never pushed, `+0x48 = 1`,
   and the three entries at `+0xF0 = 4`.
   **Then the ladder, four traps (build `20261203T060355Z`):** completion **3**,
   run-entry **0**, tick `0x142E90` **3**, frame update `0x141810` **3**. The frame ran
   exactly three times and nothing called it again — **the driver stopped driving.**
   The pump is `0x5985820` (`call 0x1416f0 / 0x141730 / 0x5985860 / 0x141810`, then
   `jmp 0x141710`), one frame per entry; above it the ladder turns into thunks and tail
   jumps (`0x59857a0 -> 0x59857c0 -> 0x5985820`, entered by `jmp` at `0x1db28db`).
   **The pump trap then split the three (build `20261203T060814Z`):** pump `0x5985820`
   ran **2**, update `0x141810` ran **3**, and the pump's recorded caller `0x59857ad` is
   inside the thunk `0x59857a0` — so one frame run came in by a different route and the
   thunk swallowed the real caller. There is **no single driver to name**, and a
   last-only cave cannot recover one: the next instrument keeps the **first N callers**
   (count at slot 0, then `N x {ret, rcx}` ring-indexed) at `0x141810` and `0x5985820`,
   plus a park-time thread read for each recorded `ret` — its state, and if waiting, the
   handle and the RVA of the wait.

   **Measured (build `20261203T061342Z`, first-eight cave):** the three frame-update
   entries are **three different context objects** (`0x65eeb53610`, `0x65efcd3670`,
   `0x65efcc5df0`) from **two call sites**: `0x1decc99` (routine `0x1decc30`, an
   activation pass that flags a range of objects `+0x74`/`+0xc8 = 2` and then runs one
   frame) and `0x5985847` (the pump, twice, by two different thunk routes `0x59857ad`
   and `0x59857eb`). **So it is not one loop that quit: three contexts each ran one
   frame and stopped.** At park there are **31 guest threads, all alive, none with a rip
   inside the image** — all parked in FEX's own wait path. Nothing died and nothing is
   parked in title code.
   **What they are waiting for (build `20261203T061740Z`, guest stack walk):** nine distinct
   innermost in-image frames across the 31 threads, and **not one of their functions
   references a file, socket or streaming import** — the only imports they reach are
   `WaitForSingleObject` (three leaf wrappers), `ReleaseSemaphore`, `GetCurrentProcess`,
   `GetLastError`, `QueryPerformanceCounter` and the CRT's
   `_invalid_parameter_noinfo_noreturn`. No `ReadFile`, no `WSARecv`, no `CreateFileW`,
   no `NtReadFile`. **The threads are parked in generic waits with no I/O frame above
   them: the title has consumed everything it was given and nothing is asking it for
   more.** Our side is not implicated; the missing piece is a **stimulus** (device
   callback, live-service push, platform frame intent), not a response. Edge: the walk
   is bounded to the first kilobyte and three in-image words per thread.
   **Edge closed (build `20261203T062252Z`, run30):** full-stack walk, 16 KB per thread,
   no word cap — **158 in-image frames, 148 distinct functions, and 0 of them reach a
   file, socket, streaming or media import** (`api-ms-win-core-file-*`, `WS2_32`,
   `WINHTTP`, `libHttpClient`, `MFReadWrite`, `MFPlat`, `Bink2`, `bcrypt` all absent from
   every frame on every stack). **`xgameruntime` retired by module name:** the image
   imports 68 modules and none is `xgameruntime`; that identifier is a name *this loader*
   synthesises, and the real platform modules are `xg_xs.dll`, `chad.dll`,
   `libHttpClient.GDK.dll`, `xapu.dll`, `XCRDAPI.dll`. All 19 waited functions and
   `0x1decc30` reach **no** platform import, so the refusal path and the waiting frames
   share no module — a retirement that cannot be reopened by finding one more caller.
   **The loop is alive (HLE log, run30):** `present` 1 → **228,000 in 48.3 s (~4,720 fps)**,
   continuously to the end of the run, against **3** entries to `0x141810`. The render loop
   is not stopped; the simulation side ran three frames. **The title is on a loading
   screen**, which explains everything at once: continuous rendering, no I/O, 111 of 115
   records never pushed, run entry never fired, three dispatches begun and never completed.
   **Frame-latency waitable: not the cause** — presents never stall, and a `Present` loop
   blocked on `GetFrameLatencyWaitableObject` would show ~60 presents/second, not 4,720.
   Our `dxgi.SwapChain` does refuse every slot above 17 (`default: return false`), so
   slots 29–33 are unimplemented, but the renderer is not waiting on one.
   **Live suspect, ours and one line:** `Present` (`case 8`) returns immediately and never
   throttles, so the title spins and any delta-time against present believes no time passed.
   **The clock, and it is ours (run30/run31):** the frame-pacing surface is
   `d3d12.Device` slots 79–81. Slot 79 ("schedules the event a frame is paced by —
   frames are not paced by anything yet") was called with **`(0,0,0,0)`**, not the
   `(2,0,0,0)` it expects; slot 80 hands out a fake `d3d12.PacingHandle`, not an event;
   slot 81 — the per-frame pacing wait from `0x2482710` — fires **76,080+ times** and is
   answered success with **zero feedback records**. So the title asks every frame whether
   it was paced and is told "yes, nothing happened": a clock that always reads zero.
   **Throttling `Present` to 60 Hz (`GDK_PRESENT_HZ=60`, opt-in) changed nothing** — tick
   3, update 3, pump 2, identical park dump — so the step is **not** gated on present
   timing. What survives is the **pacing feedback records** (status `0x1000`/`0x10000`,
   flag `+8`, handle `+0x18`) which we never write and cannot yet write truthfully: the
   consumer `0x24826A0`/`0x2482710` needs reversing first, and one parked thread
   (`0x24824c7` in `0x2481e90`) is already in that family.
   **The pacing records reversed (runs `0x24826A0` / `0xA1C290`):** the ring filer calls
   device **slot 81** (`call [rax+0x288]`, `r8d = 0x11100`, max 6 records, buffer as 5th
   arg) and proceeds **only on success AND count != 0** — so "success, zero records" skips
   the whole loop on every frame, inert rather than late. Record stride `0x38`: status at
   `+0` (`0x1000` -> code 9, `0x10000` -> code 0xa, both only when the flag at `+8` is
   **zero**), handle at `+0x18`. The consumer `0xA1C290` (guarded by the global byte at
   `0x75dedc0`, per-object block 16 x `0x90` at `0x75de4b0`) files a **QPC timestamp** for
   codes **<= 6**, does in-flight accounting for **7/8**, and for **9/10** does a single
   `mov [rdi+rax*8+0x28], r8` — it files the handle and returns. **So a `0x1000` record
   paces nothing and advances no clock.** Producing the six records would assert a
   waitable-to-frame-event association we cannot substantiate, with no effect on time:
   **do not write them.** The honest boundary: the title's frame clock is fed by QPC
   timestamps under codes 1-6 and by 7/8 accounting, on the title's side of this surface;
   the field that proves it is `[block + code*8 + 0x28]`. A truthful implementation needs
   a real present interval to report — a real display, or a synthetic one designed on
   purpose.
   **Synthetic pacing experiment (build `20261203T063959Z`, run32, `GDK_SYNTHETIC_PACING=1`):**
   real 16.67 ms deadline at the pacing query plus one `0x1000` record — and the counts
   **did not move**: tick 3, update 3, pump 2, for the third configuration running. **The
   frame clock is not the gate.** Qualification: run32's HLE log came back with only the
   battery lines (the harness lost the logcat bridge tag twice tonight, runs 31 and 32),
   so the probe's own lines are not in hand; the trap counts are fresh and are the whole
   of the evidence. **Fix the log capture before any new instrument** — it is the `| tail`
   lesson one layer out (a capture that answers "did the log device produce lines").
   With pacing retired, **the stop is inside the title's own scheduler, in a condition
   none of the seven instruments can see.**
   The open question is who calls `0x1decc30`.
   **Correction:** `[ctx+0x44c]` is **not** a skip gate in front of the tick. The
   `jg 0x141c73` path extracts `[ctx+0x450] x [ctx+0x44c]` items calling `0x145CA0`, and
   its exit `jge 0x141be3` lands *on* the tick call site, so the tick runs on every
   frame. `+0x44c` is a pending-work depth, not a pause flag.

## Where things are

- Loader source: `…/.scratch/fex/Probe/loader.cpp` (9,988 lines). The FEX tree is
  not in this checkout — at the time of writing `scripts/android/fex/` did not
  exist here. Source, build, harness and logs live in the port session's scratch
  tree,
  `<worktree>/.scratch/fex`.
  If `scripts/android/fex/` appears in the repository, it is the same tree.
- Build: `…/.scratch/fex/build-android`, binary `Bin/fexloader`.
- Harness and logs: `…/.scratch/run.py`, `…/.scratch/runNNN.log` (a plain run is
  ~470 KB, ~7,000 lines). The newest log by mtime is the one to regenerate from.
  A log is written as the run goes: a `runNNN.log` with no `guest stopped` line is
  a run still in progress, not a clean run.
- The app: the repository root — `apps/victory-android/src/bridge.rs`
  (the shim that starts the loader), `build.rs` (the link search for the loader
  library), `android/app/src/main/jniLibs/arm64-v8a/` (both `.so` files, stripped,
  committed as build inputs only if the tree says so), `android/ndk-arm64.toolchain.cmake`
  (pins `ANDROID_ABI=arm64-v8a`), `scripts/android/env.sh`, and this file.
- The launcher: `android/app/src/main/java/com/victory/android/` — `LauncherActivity`
  (five screens), `GameActivity` (the `NativeActivity` subclass that writes a run's
  ending), `OverlayService` + `HudView` + `HudLayout` (the 2 Hz floating HUD), and the
  model and plumbing — `Settings`, `Store`, `LastRun`, `Progress`, `Diagnostics`,
  `Meters`, `Native`, `Util`, `Ui`. Its data file is
  `android/app/src/main/assets/progress.properties`; the first phone session uses
  `docs/launcher-checklist.md` and `scripts/launcher-acceptance.sh`.
- Android tools: `…/.android-tools/android-ndk-r27c`,
  `…/.android-tools/sdk/platform-tools/adb.exe`.
- Fixtures: `.gitignore` ignores `*.bin` as game data, with an exception for
  `crates/victory-gpu/testdata/*.bin` — the Rust gate's `include_bytes!` needs them, so
  a checkout without them cannot build. `git status` lists the seven fixture files
  individually when the exception is in place.

### The failure mode of this project's instrument, stated once

We have now had a capped scan lie by omission, an uncapped scan lie by category, a
`disp8` scan that returned sixty false sites, a file read mid-write that reported a
probe as silent, an import table truncated mid-dump that hid the very symbol three
questions had been built on, and a `sh build_app.sh | tail` chain that swallowed the
compiler's exit status and ran the **previous APK** — producing a dump that looked
exactly like a real result. **Every one of those was a correct tool answering a
question we did not quite ask.** That is the pattern of this project, and it is worth
more to the next session than any single address in this document.

The concrete instance: for two passes the crew reasoned from "the title has no
`ReleaseSemaphore` import, so it must signal through its own wake wrappers". The import
was there — `api-ms-win-core-synch-l1-1-0!ReleaseSemaphore` at IAT `0x6793B08` — and the
dump that "proved" otherwise had been cut off mid-table by an output limit. Two scans
and a report were built on the tail of a listing that was not complete.

The build chain is the sharpest instance, because it is the pipeline whose whole job
is to report whether the thing under test was produced. `sh build_app.sh | tail` reports
the exit status of `tail`. The run then installs whatever APK was already on the phone
and the trap dumps a perfect, self-consistent dataset from the wrong binary. Since then
the chain is `build_app.sh > log 2>&1; echo BUILD_STATUS=$?` with no pipe, and the
`verified: the APK carries <timestamp>` line is the gate before any run is read.

The first-N cave added the seventh instance and the sharpest one, because it was not a
broken tool at all: a cave that keeps only the **last** caller answers "how many times"
and cannot answer "from where". Three frames arrived from three different contexts and a
last-only cave reported `last from 0x145985847` three times over, which reads as one
driver calling three times. **A last-only cave produces a count and cannot produce an
identity**; the cave now keeps the first eight `{ret, rcx}` pairs.

The counter-habit that works is not "verify more". It is: **name the exact question this
measurement answers, and check that it is the one that was asked.** A bounded
disassembly-accurate scan over the zones that matter beats a whole-image byte-pattern
scan every time, and the difference is not thoroughness — it is whether the tool's
question and ours are the same sentence.

## 29. `XblInitialize` is not a service failure, and the null store was ours (2026-12-04, 11:5x UTC)

**Cold start here.** Builds `20261204T112307Z` (stream buffer `_Init`), `113212Z`
(class-routed `QueryApiImpl` + `XNetworkingGetConnectivityHint`), `114435Z` (class
names in every unimplemented line, `GDK_NET_HINT=off` arm). Runs window96-103. Device
restored after every run (`loader.env` md5 `b5baf1db…`, `launcher.properties` md5
`0f94a8fa…`). The display brightness had drifted to 184 and was put back to 1.

### `XblInitialize` is in the image, and nothing in the loader answers it

The brief's first question — which import of ours answers `XblInitialize` — has an
answer of a different shape: **none, because it is not an import.** The image has 587
imports across 68 modules and not one name begins with `Xbl`; the only Xbox-runtime
contact is six `GetProcAddress` lookups into `xgameruntime.dll`
(`InitializeApiImpl`, `…Ex`, `…Ex2`, `QueryApiImpl`, `UninitializeApiImpl`,
`XErrorReport`), each answered by a handler. `XblInitialize` is the in-image function
at rva `0x55ea1b0`, and it has **exactly one caller**: the direct call at `0x1d4010c`,
inside the small function at `0x1d400d0` that builds `XblInitArgs` on its stack
(`[rsi+0x30]` into `+0x00`, the task-queue handle from a virtual call into `+0x08`),
calls it, and then stores `[rsi+0x18] = 1` — its own done-flag — **unconditionally**,
whatever the HRESULT was.

### The thirteen characters are a trace, not a report

`0x55ea1b0` is: validate the args pointer (`test rcx,rcx`, `E_INVALIDARG` when null) →
`call 0x55f6360` (the work; the result goes to `esi` and is the value the function
returns) → construct a `std::basic_stringstream` (RTTI on its two vtables:
`?$basic_stringstream@…` at `0x145f42df0`, `?$basic_stringbuf@…` at `0x145f42d70`) →
`operator<<(ostream&, "XblInitialize")` through rva `0x1b332b0`, the function the
Captain's notes of 04:45 already identified as `std::operator<<(ostream&, const char*)`
→ hand the message to the log sink → destroy the stream → `mov eax,esi; ret`.

**There is no test of `esi` anywhere between `0x55ea1e8` and `0x55ea2ea`.** The write
is unconditional, so the line says *the title was inside `XblInitialize`*, not *it
failed*. §28 read the destructor correctly and the report wrongly: the object being
destroyed is the trace's own stringstream, and the six null stores are its
`basic_stringbuf`'s `_Tidy()`.

### The null store is this loader's, and it is fixed

MSVC's `basic_streambuf` constructor runs `_Init()`: it points `_IGfirst`, `_IPfirst`,
`_IGnext`, `_IPnext`, `_IGcount` and `_IPcount` at the object's own `_Gfirst`,
`_Pfirst`, `_Gnext`, `_Pnext`, `_Gcount` and `_Pcount`, then clears the get and put
areas. This loader's `??0?$basic_streambuf@` handler zeroed `+0x08..+0x28` and ran
nothing else, so all six were null. `~basic_stringbuf` inlines `_Tidy()`, which calls
`setg(nullptr,…)` and `setp(nullptr,…)` — six stores *through* those pointers — and the
first one is the store at `0x55ea74d`.

The offsets are not guessed: the title's own `~basic_stringbuf` writes 8 bytes through
`+0x18/+0x20/+0x38/+0x40` and 4 bytes through `+0x50/+0x58`, which is exactly
`_IGfirst/_IPfirst/_IGnext/_IPnext/_IGcount/_IPcount` in MSVC's layout, and the title
imports `?_Init@?$basic_streambuf@` but **never calls it** (0 occurrences in every run),
so the constructor was the only place it could be done.

Measured: `null store at rva 0x55ea74d` **3-4 per run before, 0 in window96 after**.
The bridge build parks the faulting thread forever (`for(;;) pause()`), and the fault
was inside `XblInitialize` before it could return — so **every run so far killed the
title's Xbl init thread mid-trace**, and the caller's done-flag was never set.

### What the title does next: it asks for the network, 132 times a second

With the fault gone, `QueryApiImpl` starts being asked for a class it never asked for
before. The handler's first two arguments are the class id and the interface id, and
printing them names the caller: class `37e56907-2f10-41e8-b72f-36edb185331a` /
interface `bf2346b2-39af-4658-b5ea-44713c7e83b3` = **XNetworkingImpl as
IXNetworkingImpl2**, and the slot called is `+0x78` = slot 15, which with `IUnknown` at
slots 0-2 is `XNetworkingGetConnectivityHint`. Slots 13 and 14 (the UTF-16
security-information result and `XNetworkingVerifyServerCertificate`) are called too.

**23,830 calls in 180 s (132/s) in window96, every one `E_NOTIMPL`.** That is the GDK
contract read aloud: a title waits for network initialisation before using the network,
and asked "is it initialised?" it retried on the error. Answering the hint truthfully —
`networkInitialized=false`, level `Unknown`, which is what a runtime with no network
stack should say — drops it to **1-6 calls per run**; the title then waits for the
change notification (`XNetworkingRegisterConnectivityHintChanged`, slot 16) instead of
polling, and this port does not implement that either.

**The caveat that must not be lost: the A/B is one column short.** Seven runs of the
class-routed builds, and the two columns are not balanced. `GDK_NET_HINT=none` rendered
once — window101, 26 non-empty drains, 6,802 lists over 46 s — and parked once (window99).
`GDK_NET_HINT=off`, the arm that returns `E_NOTIMPL` again, parked both times (windows 100
and 104, 2 and 5 refusals). `unset` parked both times (97, 98). So the lower poll count
has *one* rendering run behind it (window101's 3 calls against window96's 23,830), and
window96 predates the class routing: the clean measurement is two rendering runs of one
binary, which this shift did not get. What the seven runs do say is that the *park* is the
historic one and is not caused by the hint answer — both `off` runs parked too — and the
census of a parked run is unchanged (window99: twelve workers on `CreateEventW` events from
rva `0x1ad0e0f`, `0 releases`; one thread on the semaphore from rva `0x55e8880`,
`0 releases`). Park frequency here has been 4-in-5 for two days and no run in this shift
should be read as evidence about it either way.

### The GDK class surface, named

`xgameruntime.lib` exports no GDK function: every call is a thunk that asks
`QueryApiImpl` for a class, calls one slot and releases. The five classes this title
asks for, in order, are in `handoffs/port-runtime/gdk-class-map.md` with their ids and
slot layouts — XThreadingImpl, XNetworkingImpl (served), XUserImpl, XPackageImpl,
XPersistentLocalStorageImpl. Every one but networkin
ing is still the generic 48-slot
object that answers `E_NOTIMPL`, and every unimplemented line now names its class.

### The new fault, and what is still open

A second guest fault appears in every post-fix run and in no pre-fix run: rva
`0x9dfc19`, fault address `0x109500000001`, on a thread whose stack holds content paths
(`.../clip_sets/...zm.tsf`) with the DirectStorage queue calls just before it. It is
downstream of what the fix unblocked and it is not yet named.

What would have to be true for the title to proceed is now a short list rather than a
hypothesis: the runtime must bring up a network (WinSock and WinHTTP over the host's
sockets, which a native process on this phone has), report the connectivity hint from
the device's real state, implement `XNetworkingRegisterConnectivityHintChanged` so the
title can be told when it changes, verify certificates for slot 14, and answer
`XUserImpl` honestly about who is signed in.

### Where the shift stopped (12:10 UTC, phone unplugged)

The last run in flight, window104 (`GDK_NET_HINT=off`), **reached its restore**: the two
device files read `b5baf1db247b1d3cd45c1380f95b7128` / `0f94a8fac7cdf90964ef2a75168fee6f`
on the device at 12:07, then `adb devices` went empty. The app was force-stopped by the run
script before that. Two things were left as they were:

- **Brightness is 1**, not the 50 % the shift-end order asked for: the order arrived after
  the cable was out. `stay_on_while_plugged_in` is 2. It had been found at 184 at the start
  of the shift and was put back to 1 then.
- **The loader** is snapshotted three ways on this device:
  `~/.capy/work/xbox-shaders/loader.cpp.XBOX-12` (current, md5 `649cf49a…`, what build
  `20261204T114435Z` carries), `…/snapshots/loader.cpp.before-networking` (`ffd2a3f5…`),
  and `…/snapshots/loader.cpp.at-XBOX-12-open` (`57a272ea…`, the state this shift inherited).

The next session's first measurement is in §29: two rendering runs of one binary, one with
`GDK_NET_HINT=off` and one with `=none`, to turn the connectivity-hint result from one
column into two.

## 30. `IXNetworkingImpl` served from our own desktop HLE, and the measure plan (2026-12-04, 14:25 UTC)

**Cold start here.** The phone is unplugged; nothing in this section has been run.

### What changed

`victory-hle`'s `xnetworking` module is the specification for the loader's
`xgameruntime.XNetworkingImpl` object (`crates/victory-hle/src/modules/xnetworking.rs`,
279 lines, written for the native desktop path): a network stack that is up and reaches
nothing, a connectivity hint that never changes, and a security allow list that comes from
the service and therefore cannot be fetched. The Android path runs FEXCore with the C++
loader, which implements the same GDK class surface separately — same answers, different
runtime, nothing shared but the semantics.

Slots 3-17 are now served in `loader.cpp`, per the table in `reports/XBOX-12.md`:
port 3074 synchronously (the two async forms report `E_NOTIMPL`: this loader has no XAsync
state machine and a fabricated completion would be a success nobody earned), register and
unregister handing out and retiring a non-zero token with a callback that never fires, the
security-information calls and `VerifyServerCertificate` answering
`HRESULT_FROM_WIN32(ERROR_NETWORK_UNREACHABLE)` `0x800704CF`, and the hint answering level
`None` (1), cost `Unknown` (0), `networkInitialized` true. `IXNetworkingImpl2`'s three
extras stay `E_NOTIMPL`, as in the desktop module. `GDK_NET_HINT=uninitialized|internet|off`
remains as a named diagnostic; unset is the offline answer.

**Verified:** the slot table by a source-extracted host test
(`~/.capy/work/xbox12/make_net_test.py`, 22 checks, all passing — it compiles the dispatch
block cut out of `loader.cpp` itself, so it tests the table in the file); and the gate —
`build_app.sh` compiled the loader, stamped and **verified the APK carries
`20261204T142412Z`**, then stopped at `adb install` with no device. **Not verified:** any
run. There is no device measurement of this build at all.

### The next session's first action

1. Plug in, then `sh I:/victory-build/build_app.sh > log 2>&1; echo BUILD_STATUS=$?` —
   the gate reinstalls, which is the step that did not happen today.
2. Three runs at 90 s each with the default (offline) hint, and one control run with
   `EXTRA="GDK_NET_HINT=off"`.
3. Read the columns in this order, and report the first two as rates, not single numbers:
   - **The connectivity poll.** `hle: XNetworkingGetConnectivityHint -> level 1 initialized
     1, N calls`. Baseline: **23,830 calls in 180 s (132/s)** with the old `E_NOTIMPL`
     answer. Expect roughly one call every 20-25 s (a slow retry, as window101 showed) —
     if N is in the thousands, the title is still retrying and the answer did not take.
   - **The gate signal: `reads` and `bytes` in the I/O census.** Baseline is
     `opens=12 reads=314 bytes=2,163,376` in 180 s, identical in a rendering run and a
     parked one. **If `bytes` climbs out of 2 MB, the title has left its gate** and
     whatever it is reading is the next thing to follow. Report bytes/s against that
     2 MB baseline.
   - Whether `XblInitialize` appears and whether anything beyond those thirteen characters
     reaches the title-text sink.
   - `draws`/`drew`/`targets` per frame and the list rate, as the shape check they have
     always been.
4. **Do not read a single parked run as evidence.** Windows 97-104 parked 6 of 8 with no
   attributable cause; a parked run says nothing about this build either way.

## 31. Four runs, one call: the poll's 132/s was the park, not the answer (2026-12-05, 03:35 UTC)

Build `20261205T032508Z` (loader md5 `b7e02493…` plus the forward-declaration fix), installed by the gate
and verified in the APK. Four runs, 90 s each, `GDK_IO_CENSUS=15`, the phone untouched between them.

| run | arm | hint calls | I/O at +90 s | lists | faults | stop |
|---|---|---|---|---|---|---|
| window110 | offline hint served | 1 | `opens=0 reads=0 bytes=0` | 0 | 1 | rva `0x2237179` |
| window111 | offline hint served | 1 | `opens=0 reads=0 bytes=0` | 0 | 1 | rva `0x2237179` |
| window112 | offline hint served | 1 | `opens=0 reads=0 bytes=0` | 0 | 1 | rva `0x2237179` |
| window113 | `GDK_NET_HINT=off` (E_NOTIMPL) | 1 | `opens=0 reads=0 bytes=0` | 0 | 1 | rva `0x2237179` |

Baselines these are read against: the poll **23,830 calls in 180 s (132.4/s)** with the old `E_NOTIMPL`
answer, and the I/O gate **`opens=12 reads=314 bytes=2,163,376` in 180 s** (1.74 reads/s, 12.0 kB/s).
Tonight: poll **1 call per run**, I/O **0 B/s**, `XblInitialize` **0** occurrences in every run.

### The control refutes the morning's reading

Section 29 recorded the poll dropping from 23,830 to 3 calls in window101 and called the answer the
plausible cause, with the A/B still owed. The `off` arm pays that debt: with the call refused again it is
still **one call**, not thousands. So the storm does not depend on what we answer — it depends on whether
the title reaches the retry loop at all. It doesn't, tonight: the trap lands ~1 s after launch (window113
logs `22:31:44.276` for a process started at `22:31:43`), the bridge parks the faulting thread, and the
run then sits in `no HLE call for 30429 ms`.

That fits the older evidence better than the answer did: window101, a *rendering* run, made **3** calls —
a slow retry — while parked runs made 23,830. The storm is a property of being parked in the networking
wait, and serving the hint only matters for runs that get far enough to retry.

### The new stop is a deliberate trap in a static initialiser

`signal 11 at address 0x0`, guest rip rva `0x2237179` — one byte past an `int3` at `0x2237178`:

```
0x223716c  mov  ecx, dword ptr [rsi + 0xc]
0x223716f  call 0x140006170          ; test ecx,ecx; setne al
0x2237174  test al, al
0x2237176  jne  0x142237179          ; only a NON-zero [rsi+0xc] escapes
0x2237178  int3
```

So it fires exactly when `[rsi+0xc] == 0`. The routine has one caller in the whole image, `0x2236da9`, and
that call site is static initialisation: `0x2236d85` allocates 0x28 bytes, `0x2236d9a` constructs it,
`0x2236da2` stores the pointer at `[rip+0x521d0af]`, then `0x2236da9` calls in. The routine deobfuscates a
string table (words at rva `0x6194ecb`) and runs `_strnicmp(..., 5)`; before the check it composes a word
from `r14` (`and 0x380`, `and 0xf0000`, `lea ecx,[r14+rax*2]`, `or ecx,ebp`) and passes it to
`0x142213030`.

**What the zero is, is unnamed.** A language/locale id or a capability flags word that static init has not
filled yet is the shape of it — the `_strnicmp(..., 5)` against a five-character name points at a locale
or platform name — but nothing yet proves which field is read, and the fault dump's leaf-only unwind does
not name the caller. It is **not** caused by the networking surface: the `off` arm hits it identically.

### Is it a regression?

The stop moved *upstream*: yesterday's runs faulted at rva `0x9dfc19` on a streaming thread with content
paths on its stack and got 12 files open; tonight's die a second in, before any content I/O. The trap
appears in **none** of the earlier logs (window96-104 and everything before it: zero occurrences), so it is
new with this build. Two changes separate the builds — the `basic_streambuf::_Init` fix and the
`IXNetworkingImpl` surface — and the `off` control excludes only the *answer*, **not the class**: the title
still gets a served `XNetworkingImpl` object in that arm, so the class's existence is untouched by the
control. Both remain live candidates:

- **`_Init`.** It is now the only loader code that changed what the title's stream/locale state looks like,
  and `_strnicmp` against a five-character name is exactly the kind of thing a broken locale field would
  feed. (The 0x28-byte object is created by a lazy singleton initialiser — `0x2236d85` allocates, stores at
  `[rip+0x521d0af]`, then `0x2236da9` calls in — so "static init" is not proven either; it may be a
  first-use path.)
- **The class surface.** Serving `XNetworkingImpl` may put the title on a path it never took before, and
  the singleton's `+0xc` field may be filled later by code that path skips.

The cheapest separation is one build, no revert: an inert `GDK_NO_NETCLASS` switch that makes
`QueryApiImpl` refuse the class exactly as the pre-port build did, then one 90 s run. If the trap goes with
it set, the class surface is the cause; if it stays, `_Init` is next, tested by rebuilding with the old
zeroing `_Init`.

### Two instrument notes

- **Per-run numbers must be scoped by pid.** The log dump is the whole logcat buffer: reading window112
  unscoped shows 1, 2 and 3 traps because it also contains 110's and 111's. Scoped to its own pid each
  run has exactly one. `adb logcat -c` does not clear this device's buffer, as recorded before.
- **`run-quick.sh` can leave the pair non-pristine.** It restores `loader.env.before-$RUN`, so a "before"
  that was itself stale propagates; window114 aborted with `STOP: loader.env is 295c42ac…`. Restored by
  pushing `loader.env.pristine` (`b5baf1db…`) and `launcher.properties.pristine` (`0f94a8fa…`) and
  verified on the device. Check the pair before every run and restore from the `.pristine` copies, not
  from a `.before-` file.

### The instrument ledger, and why the old baseline is now a memory

`GDK_IO_CENSUS` was added tonight because `PrintFileCensus` had **no caller in the tree**: the counters
incremented on every `CreateFileW/A`, and nothing printed them. The consequence is worse than a delayed
print — the figure this document has quoted for two days, `opens=12 reads=314 bytes=2,163,376`, came from
a build that no longer prints, so **no current build can reproduce it**. It is a memory, not a baseline.

That is the third silent instrument in this thread's own record — after the dump cap that truncated fault
dumps, and the two-of-five counter that reported one park as two — and the crew's count for the week is
five. The rule that follows: **an instrument is not a baseline until a current build prints it twice with
the same shape.** The fresh `reads`/`bytes` baseline therefore cannot be established by comparing tonight's
zero to the old twelve; it has to come from a run of this instrument on a build that reaches content,
which is the same run that settles the `_Init` question above.

### Two bisect runs: neither the class routing nor `_Init` is the trap's cause (2026-12-05, 04:00-04:15 UTC)

One build cannot separate two changes, so both got an **inert off switch** — unset, they change nothing:

- `GDK_NO_NETCLASS=1` hands `XNetworkingImpl` the generic object exactly as the pre-port build did, so
  `QueryApiImpl` routes the class nowhere and slot 15 falls back to the generic stub.
- `GDK_NO_STREAMBUF_INIT=1` makes `??0?$basic_streambuf@` do what it did before the fix: zero
  `+0x08..+0x28` and stop, without `_Init()`'s six field assignments.

| run | build | variable | trap `0x2237179` | lists | I/O |
|---|---|---|---|---|---|
| window115 | `20261205T033857Z` | `GDK_NO_NETCLASS=1` | **1** | 0 | `opens=0 reads=0 bytes=0` (+75 s) |
| window116 | `20261205T034224Z` | `GDK_NO_STREAMBUF_INIT=1` | **1** | 0 | `opens=0 reads=0 bytes=0` (+45 s) |

Both exclusions hold: with the class refused the trap fires, and with the old zeroing constructor the trap
fires. Note window116 also shows **0** occurrences of the old null store at `0x55ea74d`, because the title
never gets as far as `XblInitialize` — the trap precedes it.

So the trap is **not** the hint answer, **not** the class routing, and **not** the `_Init` behaviour. What
remains between the build that reached its frame loop (window96-104) and this one is the class plumbing as
a whole (three classes now get per-class objects, not one), the `GDK_IO_CENSUS` thread (new host code, and
mechanically unable to write guest memory, but not excluded by a run), and the fresh install. The bisect
that settles it is a build from `~/.capy/work/xbox-shaders/snapshots/loader.cpp.at-XBOX-12-open`
(`57a272ea…`), which reproduces the rendering configuration exactly; if that build traps too, the cause is
outside `loader.cpp`.

### What this costs, stated as rates

| column | baseline (180 s, pre-port) | tonight (180 s, window114) | rate |
|---|---|---|---|
| hint calls | 23,830 | 1 | 132.4/s → 0.006/s |
| reads | 314 | 0 | 1.74/s → 0 |
| bytes | 2,163,376 | 0 | 12.0 kB/s → 0 |
| command lists | ~55,000 | 0 | ~318/s → 0 |

The first line is not a networking result (§31 above): the control proves the fall survives a refused call.

### The bisect: the loader is innocent, and the trap is device state (2026-12-05, 04:47 UTC)

`run-quick.sh` cannot A/B the loader by itself, because the loader is compiled from a snapshot that has to
be swapped in, so the bisect ran as a build: `snapshots/loader.cpp.at-XBOX-12-open` (`57a272ea…`) — the
loader as it stood **before any of tonight's changes** — through the gate as `20261205T034639Z`, then one
90 s run (window117, default hint). The staged `libvictoryloader.so` was checked for the two switch strings
the current loader carries and had **zero** of them, so the snapshot was really what ran.

| run | loader | trap `0x2237179` | lists | `XblInitialize` |
|---|---|---|---|---|
| window117 | pre-port snapshot `57a272ea…` | **1** (pid 10452, 22:48:13.980–22:49:41.442) | 0 | 0 |

**The old loader traps identically.** That loader predates the class surface, the `_Init` fix, the census
and both switches, and the same configuration reached its frame loop this morning (~55,000 lists). So the
trap is **not in `loader.cpp`** and not in the Rust host, whose sources did not change today.

**It is also not a lost-data path.** The reinstall kept the app's data: `files/victory/` carries
`title/game_scarlett_master.exe` (120,181,760 bytes, 2026-11-30 17:53), the `title-text.log` sink still
holds exactly the thirteen characters (dated 06:52, untouched tonight), and the directory mtimes are
11-26/12-03/12-04 02:22 — none from tonight's install. So there was no first-run wipe to explain a
zeroed singleton field.

What is left is the device itself. Measured at 04:48 UTC, before the reboot: **uptime 270,117 s (75 h)**,
`MemFree 166,192 kB` of 11,377,916 kB (`MemAvailable` 2,321,028 kB). The phone has run ~20 bring-up runs
plus the day's work without a restart. The test is a reboot and one more run — see the stop below, which is
where this ended.

### Where the night ended: the phone did not come back

I rebooted the phone at 22:49 local (04:49 UTC) to test the device-state hypothesis. **`adb` has not seen
`R3GYB059FHF` since**, across three checks and a server restart over ~4 minutes, and nobody is awake to
unlock or re-authorise it. Two consequences for the next session:

1. **The pair is probably not pristine.** window117's cleanup failed (`EXIT=127`,
   `error: device 'R3GYB059FHF' not found`) after its log was already dumped, so `loader.env` on the device
   is most likely the run's variant with `GDK_IO_CENSUS=15` in it. Check `md5sum` before any run and push
   `loader.env.pristine` (`b5baf1db…`) if it does not match.
2. **The installed APK is the bisect build** `20261205T034639Z` — the pre-port snapshot loader — not the
   tree's. The tree's `loader.cpp` is back to the current version (`0589ad15…`, both inert switches), so
   the gate must be run once before the next device work to put the current loader back in the APK.

The reboot test itself is the first thing to finish: if the trap is gone after the restart, the stop was
device state and the fresh `reads`/`bytes` baseline comes from that same run; if it is still there with an
untouched loader, the next suspect is the title's own timing-dependent initialisation, and the run to
design is one that samples the offending singleton (`[rip+0x521d0af]`) rather than the fault.

### The branch the bisect took, and the order the patches land in (2026-12-05, 04:55 UTC)

The bisect answered the binary question in the direction that makes the loader innocent: **the pre-port
loader traps too**. Three consequences, in order:

1. **The trap is device state, not our code** (see above). The next run, once the phone is reachable and
   has been restarted, is the whole test: gone → device state, and the same run supplies the fresh
   `reads`/`bytes` baseline; still there → the title's own timing-dependent init, and the instrument to
   build is a sample of the singleton at `[rip+0x521d0af]`, not another read of the fault.
2. **XBOX-5's class port is not applied until the trap is understood.** It is in
   `handoffs/port-runtime/` (`gdk-class-port.patch`, `apply_gdk_class_port.py`, a test seam that executes
   every slot) and gives nine classes their own objects plus offline `XUserImpl`, `XDisplayImpl`,
   `XSystemImpl`, `XThreadingImpl`. A seventeen-slot dispatch change laid on top of a one-second stop would
   confound every measurement taken after it. **One variable at a time.** It is still the right next step —
   it was right before tonight — and it is *not* to be reverted: the reason to hold it is sequencing, not
   doubt.
3. **The real next piece is an `XAsync` block engine.** `XUserAddAsync` and `XUserAddResult` — the two calls
   that sign a user in — cannot complete in this loader, because there is no async block engine to carry
   them. XBOX-5 is building it, so the chain lands as base → class port → async engine, in that order.

For the person reading this in the morning: **the title now dies about a second after launch at a rva no
log has ever seen, and it started doing that within two hours of the networking work.** It is not progress,
and — after the bisect — it is not a regression in our code either: the same loader that reached its frame
loop this morning traps identically on this device tonight, which had been up 75 hours. That is not a
comfortable sentence to write, and the alternative was to write the more flattering one and be wrong.

### Port readiness: XBOX-5's class port applies cleanly, minus one line of mine (04:55 UTC)

The port was applied **to a scratch copy only** — nothing was installed, and the tree's loader is unchanged.

- **Against the current loader as it stands (`0589ad15…`): refused.** `apply_gdk_class_port.py` stops with
  `kind routing anchor appears 0 times, expected 1: has the loader moved?` — the anchor is the single
  `const char* kind = class_id == XNetworkingImplId ? …` line, and tonight's `GDK_NO_NETCLASS` switch
  replaced it with a five-line block. That is the whole collision: one line, one anchor.
- **Against the same loader with that switch removed: applies cleanly** — `applied: class table, kind
  routing, four dispatch blocks`.
- **The test seam passes.** `class-slot-test/make_class_test.py` extracted 8,213 bytes / 206 lines and found
  `XThreadingImpl`, `XUserImpl`, `XDisplayImpl`, `XSystemImpl` present; `class_slots_test.exe` exits 0 with
  `ok: every class slot answers what the table says`. The refusals it prints name the missing engine in the
  loader's own words: `XTaskQueueDispatch` — "this loader has no scheduler"; `XUserAddAsync` and
  `XUserAddResult` — "this loader has no XAsync block to complete, and a block completed by hand is a
  success nobody earned".

So when the port lands, the switch folds into the new routing (or is dropped — its only purpose was tonight's
A/B, and that question is answered: the class routing is not the trap's cause).

### The singleton sample is built and compiled, and not run (04:56 UTC)

One inert block in the fault dump, gated on `GDK_TRAP_SAMPLE`: it reads the lazy singleton at rva
`0x744ae58` (the slot `0x2236da2` stores, `mov [rip+0x521d0af], rsi` resolved from the next instruction at
`0x2236da9`) and prints its first eight dwords — `+0x0c` is the field the trap tests — behind
`GuestReadable`, so a bad pointer prints "not readable" instead of faulting in the handler.

Built through the gate as **`20261205T035420Z`**: the loader compiled, the APK was packaged and verified
with that stamp, and only the install refused (`adb: no devices/emulators found`) — the expected outcome
with no phone. **Nothing was run.** Snapshot: `~/.capy/work/xbox-shaders/loader.cpp.XBOX-12-trap-sample`
(md5 `00bdf58f…`); the tree's `loader.cpp` is back to `0589ad15…` so the first device run is the current
build with no port and no sample.

### The switch is gone and the port applies at the tree's own md5 (2026-12-05, 04:59 UTC)

`GDK_NO_NETCLASS` is removed from `loader.cpp` (`0589ad15…` → **`5694f76a…`**); `GDK_NO_STREAMBUF_INIT` and
the census stay. Reasons, in the order they matter: the switch's question is answered (the bisect cleared the
class routing), and it was the only thing standing between XBOX-5's applier and a clean run.

- **The applier applies cleanly at `5694f76a…` with no hand edits**: `applied: class table, kind routing,
  four dispatch blocks`.
- **The seam still passes on that applied copy**: 8,213 bytes / 206 lines extracted, the four class blocks
  present, exit 0, `ok: every class slot answers what the table says`.
- **It compiles**: build `20261205T035701Z` took `5694f76a…` through the gate, and the APK was packaged and
  verified with that stamp; only the install refused (`adb: no devices/emulators found`). Snapshot
  `~/.capy/work/xbox-shaders/loader.cpp.XBOX-12-final`.
- Nothing was installed; the applied copy is a scratch file (`~/.capy/work/xbox12/port-check/`).

So the morning is three steps with one variable each and no decisions: **gate (reinstalls, gives a current
build) → one run (does the trap survive the reboot, and what is the fresh `reads`/`bytes` baseline) → apply
the chain, gate again, measure against that baseline.**

## 32. A clean boot does not clear the trap, and the object behind it is a zeroed block (2026-12-05, 23:53-00:10 UTC)

**Step 0, device.** `loader.env` was `0a46b465…` and `launcher.properties` `b4aa868b…` — both switched, as
predicted, by window117's failed cleanup. Restored from `.pristine`, verified on the device
(`b5baf1db247b1d3cd45c1380f95b7128` / `0f94a8fac7cdf90964ef2a75168fee6f`), stale copy kept at
`~/.capy/work/xbox-shaders/loader.env.stale-<ts>`. Uptime at that moment: **1,758 s**, so the phone had
rebooted since the night before. Brightness was **148**, set to **1**.

**Step 1, one run of the current build.** Gate `20261205T235404Z` (tree loader `5694f76a…`: no port, no
sample, `GDK_NO_STREAMBUF_INIT` only) installed, one 180 s run (window118, pid 28253), nothing else applied.

| run | build | trap `0x2237179` | census at +180 s | lists | hint |
|---|---|---|---|---|---|
| window118 | `20261205T235404Z` | **1** | `opens=0 reads=0 bytes=0` | 0 | 1 call |

**The trap survives a clean boot.** A 75-hour uptime and 166 MB of free memory are therefore not the cause;
that hypothesis is dead. **The fresh baseline is 0 reads / 0 B in 180 s**, printed by a current build — the
number to measure the chain against, and not a comparison with the old 2,163,376.

**Step 1b, the sample.** `GDK_TRAP_SAMPLE` (`00bdf58f…`) built and run, and its first answer was a own goal:
it sampled rva `0x744ae58`, which is not the global — the store at `0x2236da2` is `mov [rip+0x521d0af], rsi`
from the next instruction `0x2236da9`, so the target is **`0x7453e58`**. window119 printed `0x0`, which is
what reading the wrong slot looks like. Corrected build `20261206T000349Z`, window120:

```
loader: singleton rva 0x7453e58 = 0x67beaf9b00;
        +0x00 00000000 +0x04 00000000 +0x08 00000000 +0x0c 00000000
        +0x10 00000000 +0x14 00000000 +0x18 00000000 +0x1c 00000000
```

The singleton exists and **every field is zero** — not only `+0x0c`, the one the trap tests. Three facts from
the image explain it, and they say the trap is the title checking an invariant it has not yet established:

1. **The constructor the initialiser calls is a zero-fill.** `0x2236d9a` calls `0x14582a610`, which is
   `mov rax,rcx; vxorps xmm0; mov [rcx+0x20],0; vmovups [rcx],ymm0; ret` — six instructions, no fields set.
2. **The function only ever *writes* `+0xc` after the check.** In `0x2236e00` the only store is
   `0x22372a5: mov [rsi+0xc], ecx`; the check at `0x223716c` reads it earlier, and `0x2237176` traps when it
   is zero. So the value must arrive **with the object**, from whoever prepared it.
3. **Nothing calls the initialiser directly.** There is no `call rel32` to `0x2236d51` or `0x2236d85` anywhere
   in the image, so the path is entered through a pointer, a vtable slot or a registered callback.

So the title is on a path where a lazily-created object is handed to a routine that expects a prepared one.
The next probe is not the fault and not the object: it is **who reaches `0x2236d51`** — a breakpoint on the
function through the loader's `GDK_RIP_SAMPLE`/dispatch tracing rather than another read of `+0xc`.

### 32a. Three answers: no SEH dispatch, no registrant, no missing data (2026-12-06, 00:30 UTC)

**1. A guest fault is parked, and that is neither Windows recovery nor Windows termination.** The loader's
fault path under the bridge is (`Probe/loader.cpp`, the signal handler): print the dump, then
`printf("loader: the guest faulted; parking this thread so the host keeps its frame"); for (;;) pause();`.
There is **no guest exception dispatch** — nothing builds an `EXCEPTION_RECORD` for a hardware fault, nothing
walks the image's `.pdata`/`__C_specific_handler` chain, and the title's own handlers are never given the
chance to recover. On Windows the same fault dispatches the title's SEH, then `UnhandledExceptionFilter`,
then terminates the process. This loader *does* answer `UnhandledExceptionFilter` as an import (prints code,
flags, address, two info words, returns 0), but that arm is only reachable when **guest code** raises; it is
never on the path from a host `SIGSEGV` in translated code.

The cost is measured, not theoretical: a parked thread keeps its locks, so the fault becomes a stall rather
than a crash — the loader's own comments record seven threads queued on a mutex whose holder sits in
`sigsuspend`, and the same mechanism hid the `streambuf::_Init` null store for a day by freezing the Xbl
init thread instead of killing it. Two consequences for every reading we take: a run can "continue" with dead
threads, and the fault count understates what happened.

**And the trap is not SIGTRAP.** The `int3` at `0x2237178` surfaces as **`signal 11` (SIGSEGV) at address
`0x0`**, so the loader's existing explore path — `GDK_D3D_EXPLORE` steps over `Fault.Signal == 5 &&
Fault.TrapNo == 3`, up to 400 times — does not apply to it. A "pretend the check passed" probe on this stop
needs that condition widened to int3-as-SIGSEGV, which is a separate, small change.

**2. There is no registrant for the initialiser — my earlier framing was wrong — but the function around it
registers a callback.** No `call rel32`, no `lea rip`, and no 8-byte pointer anywhere in the image names
`0x2236d51`. The init block is a *branch target*: the function is `0x2236c90` (after `int3` at `0x2236c8f`),
and `0x2236ccb: cmp qword [0x7453e57], 0 / je 0x2236d85` is an MSVC lazy-static guard — a **byte** at
`0x7453e57` with the payload pointer at **`0x7453e58`** beside it. `0x2236c90` has exactly one call site,
`0x2240ea6`, inside a function starting at `0x2240d9f` that itself has no direct callers (entered through a
pointer). On entry, `0x2236c90` stores a callback — `0x4ec7c90` — into the global at `0x68929a9`, and the
call site immediately before it passes the string **`"americas"`** to a trace call.

Inside `0x2236e00` the trap is the **shared error exit**, not an assertion about the object: several branches
jump to `0x223716c` (`je 0x14223716c`), the first being `call 0x14056eb10` returning false — a lookup against
an obfuscated stack string (built at `0x2236e3e`-`0x2236e99`, key `0x9030204fcf3f0fe` / `0x98c6d009`) and the
table at `0x4556350`. So the region/locale-ish initialisation fails a lookup, bails to the error path, and
`[rsi+0xc] == 0` is simply how that path ends. **Next probe: identify `0x14056eb10` and decode that stack
string** — that names what the title is looking for, which is more useful than another reading of the fault.

**3. The app data is not fresh, and no file is missing.** `files/victory/title/game_scarlett_master.exe`
(120,181,760 B, 2026-11-30 17:53) and `title-text.log` (13 B, 2026-12-04 06:52) are both there; the directory
mtimes are 11-26 / 12-03 / 12-04 02:22, all older than tonight's installs; `shared_prefs` holds only
`android.app.ActivityThread.IDS.xml` (108 B), which the framework writes; `dxil/` and `shaders/` are our own
loader's dumps. The title writes exactly one file of its own, the sink, and it is present with its old date.
**A missing first-run marker would have to live in that directory and there is none** — the hypothesis is
unsupported by the data, though not provable without knowing what the title writes on a successful run.

### 32b. The locale answers, the correction on `GDK_D3D_EXPLORE`, and the `G:` probe (2026-12-06, 00:40 UTC)

**What we answer for locale.** `GetUserDefaultLocaleName` and `GetSystemDefaultLocaleName` return the wide
string **`en-US`** (6 bytes including the null, `ERROR_INSUFFICIENT_BUFFER` below that);
`LocaleNameToLCID` returns **`0x0409`**; the TEB's `CurrentLocale` at `+0xE8`/`+0xEC` is **0**. Nothing we
answer is the string `americas`, and a run shows the title makes **no** locale, language, geo or timezone
call at all — no `GetLocaleInfo*`, no `GetUserDefaultUILanguage`, no `GetSystemDefaultLCID` appears in
window118's dispatch trace. So the `"americas"` string is not fed by an OS locale answer of ours.

**Correction: `GDK_D3D_EXPLORE` already covers this trap, and my SIGSEGV claim was wrong.** The handler logs
two different things and I read only one of them. The **guest** exception is
`signal 5 trap 3 code 0x80 at rip 0x142237179 fault 0x0` — the explore branch's exact condition
(`Fault.Signal == 5 && Fault.TrapNo == 3`). The `signal 11 at address 0x0` line is the **host** signal, a
separate report from the same event. So no widening is needed: an `int3` in translated code reaches the
explore branch already, and the probe is a run with `GDK_D3D_EXPLORE=1` and no code change.

The same dump carries the state the sample does not: `rsi 0x67bfd29b00` (the object), `rdi 0`, `rdx` garbage,
and the obfuscated key word `0x9030204fcf3f0fe` on the stack.

**And the call immediately before the trap names a different suspect.** `call 40210` is
`GetFileAttributesW("G:/appdata0.rpf")` → **not found**; `call 40211` is the one that reaches the trap.
`NormalizeContentPath` maps `G:/x` to `<content dir>/x`, so the title probed for
`files/victory/title/appdata0.rpf` and it is not there. That is a correct "not found" — the file genuinely
does not exist — and it is the last thing the title does before the region/config path fails. So the trap may
be downstream of a **missing content file** rather than of a letter the title cannot read.

### SEH: recorded, deferred (2026-12-06)

Not a decision for tonight; written down so it is not re-derived. **What Windows does:** a hardware fault in
the title generates an `EXCEPTION_RECORD`, dispatches the guest's own handlers through the image's
`.pdata`/`__C_specific_handler` chain, calls `UnhandledExceptionFilter` if none takes it, and terminates the
process if that returns `EXCEPTION_EXECUTE_HANDLER`. **What this loader does instead:** prints the dump and
parks the faulting thread forever (`for (;;) pause();`) under the bridge. **Two consequences, both measured:**
a parked thread keeps its locks, so one fault becomes a stall with other threads queued behind it (the loader
itself has recorded seven queued on a mutex whose holder sits in `sigsuspend`); and every fault count we own
counts stalls, not crashes — which is how the `streambuf::_Init` null store hid for a day. **What would have
to be true to justify implementing it:** a fault the title would genuinely recover from, i.e. evidence of a
guest handler that expects to run. Without that evidence, SEH dispatch is work spent to change a stall into a
recovery nobody asked for. Tonight's work is upstream of it either way.

### 32c. The explore probe existed and could never fire (`< 0`), and the locale question answered (2026-12-06, 00:45 UTC)

**The probe was already in the host signal handler and its bound made it dead.** `Probe/loader.cpp` carries
the step-over in two places: `LoaderSynchronousException` (`GDK_D3D_EXPLORE`, `Fault.Signal == 5 && TrapNo ==
3`) and the host signal path, where the condition read

```cpp
if (trap && D3DExploring() && stepped.fetch_add(1) < 0) {
```

`stepped` starts at zero, so `0 < 0` is false: the branch could not run until the counter wrapped through two
billion traps. That is why window121 parked with `GDK_D3D_EXPLORE=1` set and the switch confirmed in the log
(`a loader switch is set name=GDK_D3D_EXPLORE value=1`) — **the instrument was in the tree, switched on, and
incapable of firing.** Fixed to `< 400`, the bound the guest path uses; build `20261206T001423Z`. Snapshot
`~/.capy/work/xbox-shaders/loader.cpp.XBOX-12-explorefix` (`cd8e7423…`).

This is the fourth dead instrument this thread has found — after the dump cap, the two-of-five counter and
`PrintFileCensus` with no caller — and the first one that was *supposed* to answer the question we were
asking when we found it.

**Locale, answered concretely.** `GetUserDefaultLocaleName` / `GetSystemDefaultLocaleName` → wide `en-US`
(6 bytes with the null, `ERROR_INSUFFICIENT_BUFFER` below); `LocaleNameToLCID` → `0x0409`; TEB `CurrentLocale`
at `+0xE8`/`+0xEC` → 0. No run shows the title making any locale, language, geo or timezone call, so
`"americas"` is not an answer we feed it. The string sits at four places in the image (`0x6779d6a`,
`0x677b78f`, `0x677bb41`, `0x678268f`) with no `europe`/`asia`/`japan` siblings, so it is a tag rather than
one entry of a region list.

**And the call immediately before the trap is a content probe:** `GetFileAttributesW("G:/appdata0.rpf")` →
not found, one call before the trap (`40210` then `40211`). `NormalizeContentPath` maps `G:/x` to
`<content dir>/x`, so the title asked for `files/victory/title/appdata0.rpf`, which does not exist — a
correct not-found, and the last thing the title does before the region path fails.

### 32d. The probe ran: 339 step-overs, and the title does not move (2026-12-06, 01:20 UTC)

Build `20261206T001423Z` (the explore-bound fix), one 180 s run with `GDK_D3D_EXPLORE=1` (window122,
pid 32000), nothing else changed:

| column | value |
|---|---|
| traps stepped over | **339**, every one at `0x2237178` (rate 1.88/s) |
| distinct trap sites | 1 |
| other guest exceptions | none — `0x2237179` is the only fault rip in the run |
| command lists | **0** |
| I/O census | `opens=0 reads=0 bytes=0` at every sample through **+180 s** |
| "four hundred traps stepped over" | not reached |

**So skipping the failed check does not let the title past it.** It re-enters the same initialisation about
twice a second and fails the same lookup each time; stepping over the `int3` only lets the error path return
and the caller retry. That rules out the trap itself as the structural blocker: **the blocker is the failing
lookup upstream, and the trap is its per-attempt exit.**

This is the first run in which the explore instrument actually fired — it had been dead since it was written
(§32c, `stepped.fetch_add(1) < 0`) — and it cost one build and one run to answer what two days of reads of
the fault could not.

**What that leaves:** the lookup at `0x14056eb10` (table `0x4556350`, obfuscated key built at `0x2236e3e`, the
string `"americas"` passed at the call site `0x2240ea6`), and the content probe
`GetFileAttributesW("G:/appdata0.rpf")` → not found one call earlier. Either the title cannot find a file it
needs, or it cannot resolve a name in its own table; both are upstream of the trap and neither is answered by
reading the fault again.

## 33. The regression was a missing content service, not the title or the loader (2026-12-06, 01:30 UTC)

**Root cause.** The title's content is served over a reverse tunnel: a host HTTP range server
(`~/.capy/work/content-server.py`, serving `C:/Downloads/GTA6.XboxPersonalDump` on `127.0.0.1:7137`) reached
from the phone as `127.0.0.1:7002` by `adb reverse tcp:7002 tcp:7137`, with `loader.args` reading
`files:7002` / `source:stream`. **Both halves were down**: no listener on 7137 on this machine, and
`adb reverse --list` empty — `adb reverse` does not survive a reboot, and the host server died with its
session. That is the difference between the runs that reached the frame loop and every run tonight.

**Restored, and the difference is total.** After starting the server and re-creating the tunnel, the device
itself fetches `http://127.0.0.1:7002/appdata0.rpf` → **HTTP 206, 8,880 bytes** — the exact size the good runs
reported from "the remote content source". One 180 s run (window123, build `20261206T001423Z`, nothing
applied):

| column | window118 (no content service) | window123 (service restored) |
|---|---|---|
| `GetFileAttributesW("G:/appdata0.rpf")` | not found | served (8,880 bytes) |
| `CreateFileW("G:/…")` opens | 0 | **13** (12 packages + appdata0, 1 failed) |
| reads | 0 | **756** |
| bytes | 0 | **278,872,752** (279 MB) |
| command lists | 0 | **8** |
| trap `0x2237179` | 1 per run, every run | **gone** |
| fault present | `0x2237179` | `0x9dfc19` — yesterday's known stop |
| connectivity hint | 1 call | 6,000 calls |

**So the "one-second trap" was the title retrying an initialisation whose content could not be found.**
`G:/appdata0.rpf` is the first file it asks for, and with no answer it re-enters the same path ~1.9 times a
second (the 339 step-overs in §32d) and never opens anything. Nothing in the loader, the class surface, the
`_Init` fix or the device state was responsible; every exclusion tonight was correct and every one of them
was about a red herring.

**What the numbers say now.** With content flowing, the title opens its twelve packages, reads 756 times and
moves 279 MB in 135 s (2.1 MB/s), submits 8 command lists, and then stops at **`0x9dfc19`** — the streaming
thread fault recorded before tonight. So the next real stop is the one from yesterday, and the old
`opens=12 reads=314 bytes=2,163,376` baseline is not comparable: it was a run whose content source answered
8,880 bytes, not one that streamed the packages.

**Operational rule, and it belongs at the top of the run procedure:** before any run, check **both** halves of
the content source — a listener on the host port and `adb reverse --list` — and note that a phone reboot
silently removes the tunnel while the loader reports only "not found". The loader's own log has carried this
failure mode before (`GetFileAttributesW("G:/appdata0.rpf") -> not found` … "nothing in the log says the
service is missing"); it now has a second occurrence and a one-line check.

### 33a. The content source is a gate now, and `0x9dfc19` is a null-return trap (2026-12-06, 01:40 UTC)

**The gate.** `run-window.sh` and `run-quick.sh` now verify both halves of the content source **before**
anything else, and they repair the common case instead of waiting to be told: if nothing is listening on
`127.0.0.1:7137` the script starts `content-server.py` and waits up to ten seconds; if
`adb reverse --list` lacks `tcp:7002` it creates `adb reverse tcp:7002 tcp:7137` and says so; if either step
still fails it **refuses with a named message and a distinct exit code** (`6` no server, `7` no tunnel) —
"the title would run starved and look confused". Tested three ways: service up → one line and it proceeds;
tunnel removed → detected, restored, proceeds; server unreachable (`CONTENT_PORT=7999`) → `STOP`, exit 6.

That check is the instrument the night was missing. A title that answers nothing looks identical whether it
is confused or starved, and both of tonight's wrong conclusions came from not being able to tell.

**`0x9dfc19`, named to the instruction.** It is the same shape as `0x2237179`: an error exit. The branch is
single and direct —

```
0x9dfac4: call 0x1409dfc30
0x9dfac9: mov  r12, rax
0x9dfacc: test rax, rax
0x9dfacf: je   0x1409dfc18        ; NULL from the call → int3
0x9dfad5: ...                     ; otherwise carry on with r12
```

and `0x9dfc18` is the only `int3` any branch reaches (one branch to it in the whole image, the `je` at
`0x9dfacf`). So the title traps because **`0x9dfc30` returned NULL**, called with `rcx = r14`, `edx = ebx`,
`r8d = 1`, `r9d = 0`, `[rsp+0x20] = rax`. The trap's own registers carry `rdx = 0x109800000001` and
`rcx = 0x1471c27c0`.

window123 also carries a second, unrelated fault on a sibling thread: `signal 11 at address 0x683051dce5`,
guest rva `0x4fc21f5`, with `rcx` equal to the fault address and `rdx = 0` — a read through a corrupted
pointer, not a trap.

**Next step:** read `0x9dfc30` — what it allocates or looks up, and which of its returns is the null — and
check the value the sibling thread faulted on (`0x683051dce5`, low bits `0xdce5`) against what the read path
produced.

### 33b. The null's origin: a big-endian parser rejected the buffer (2026-12-06, 01:50 UTC)

`0x9dfc30` is a factory: `operator new(0xf0)` → construct (`0x4788cb0`) → `call 0x407e700(obj, buf,
len, 1, 0, …)` → `test al,al / je 0x9dfd04` → **destroy, `operator delete(0xf0)`, `xor esi,esi`, return
NULL**. So the null is not an allocation failure: it is `0x407e700` **returning false**.

`0x407e700` is a parser of big-endian records. Its first decisions:

```
0x407e731: test rdx, rdx        ; buffer pointer
0x407e737: test r8d, r8d        ; length
0x407e73d: test al, cl / jne ok ; either zero → status 2, fail
0x407e757: movbe r14d, [rdx+4]  ; declared length, big-endian
0x407e765: cmp r14d, r8d
0x407e768: jbe ok               ; declared length > buffer length → zero everything, fail
```

So the title builds a content record from a blob and rejects it when the buffer is null/empty **or when the
blob's declared length is larger than the bytes handed to it**. That is a legitimate rejection — the question
is what produced the buffer.

**Correction (2026-12-06 01:30 UTC).** The paragraph that follows in this section was written before the trap
was read out over three runs; it is wrong on the point it calls its finding, and §33c has the measurement.
`rdx` at the trap is **not** the record buffer: the trap is at `0x9dfc18` in the caller `0x9df9d0`, reached
only through the `je` at `0x9dfacf` after `0x9dfc30` returns NULL, and that path runs `mov edx,0xf0` →
`operator delete` (`0x4d9c130` → `0x4d9c150` → `0x3ab0`, a CRT virtual free) immediately before the `int3`.
So `rdx` is an allocator leftover, and it reads `(thread_id << 32) | 1` (`0x109800000001` with thread 4248,
`0x109700000001` with thread 4247) because the CRT free stores the owning thread id in the block header. It is
neither a pointer nor ours, and `0x683051dce5` is a separate real fault in the string hasher, still untied.

**Next:** §33c — the record is real, it is in `anim.rpf`, the parser walks it to `0x8BE59C` and reads
uninitialized memory where the record's 116-byte trailer belongs.

---

### 33c. The record is real, and it is 116 bytes short in memory (2026-12-06, 01:30 UTC)

The rejected buffer is not stale garbage and it is not built by us. It is an RPF9 entry from `anim.rpf`,
and every byte of its first `0x340000` bytes decodes back to the archive.

**Where it is stored.** The record's stored form is two ranges in `C:/Downloads/GTA6.XboxPersonalDump/anim.rpf`:

| range | bytes | what it is |
| --- | --- | --- |
| `0x1062d4000`..`0x1063c950b` | 52 zlib ranges (10,831–52,635 each) | decodes to exactly `0x340000` bytes, byte-identical to the buffer's first `0x340000` |
| `0x1063c9510`..`0x106947b20` | `0x57e610` = 5,760,528 | the record's tail, read by the title as 88 contiguous 64 KiB blocks |

The tail region's last 116 bytes are a **plaintext** `LGID`(8) + `LRSC`(0x58) + `CHKS`(0x14) trailer
(`4c 47 49 44 00 00 00 08 4c 52 53 43 00 00 00 58 … 43 48 4b 53 00 00 00 14 00 8b e6 10 cb 83 c6 2d 7a 70 70 70`),
and its `CHKS` total field is `0x008BE610` — **exactly** the length the title passes to `0x9dfc30`. So the record
is `[chain 0x340000][tail payload 0x57e59c = 5,760,412][trailer 116]` = `0x8be610`, the chain tiles with zero
slack, and the declared size is right.

**What is in memory.** `record.bin` (9,168,400 bytes, pulled three times, `GDK_RECORD_WATCH`/`GDK_RECORD_DUMP`):
the chain part is byte-identical to the archive; the tail holds exactly the 5,760,412 payload bytes, ending at
`0x8be59c`; the last 116 bytes are **uninitialized** — they differ between runs (zeros in window125, small ints
in window126) and carry no relation to the archive (zero matching 8-byte windows at any delta against the stored
tail, and the stored payload is 8.00 bits/byte against 2.30 in memory).

**Why the parser says no.** `0x407e700` walks big-endian sections by their declared length, requiring each
length to fit the buffer, and after each section it reads the next magic, accepting `pppp` as the chain end.
Over the buffer actually passed it walks

```
0x000000 PSIN len 0x3340c0 -> 0x3340c0
0x3340c0 LSCH len 0x4c8    -> 0x334588
0x334588 LENM len 0xb0     -> 0x334638
0x334638 LSNS len 0x589f64 -> 0x8be59c
0x8be59c magic 0x144a215b  (stale)  -> unknown
```

and the unknown-magic path at `0x407f1c4` sets status **1**, returns through `0x407eb4a` with `[rsp+0x28] = 0`,
so `eax` comes out zero and the factory takes its delete-and-return-NULL branch. With the trailer present the walk
would instead be `LGID`(8) → `LRSC`(88) → `CHKS`(20), landing on `0x8be610` = buffer end, which is the shape the
parser accepts. That is the whole causal chain from the archive bytes to the `int3`; it needs no tagged pointer.

**Open, and the one run that closes it.** The trailer bytes were delivered — the title's own last read is
`anim.rpf 0x106939510..0x106947b1f (58,896)`, which contains them — so either the title's tail decode drops the
116 plaintext bytes after the payload, or the last read reached the loader short and the decode never saw them.
`GDK_READ_AUDIT` (gated, inert) is in `loader.cpp` and logs `want` vs `got` for every short body and every read
inside the record's window with the first served bytes. Rebuild (`sh I:/victory-build/build_app.sh`) and run

```
RUN=window128 EXTRA="$(printf 'GDK_READ_AUDIT=1
GDK_RECORD_WATCH=1
GDK_RECORD_DUMP=1')" sh run-quick.sh 45
```

then pull `files/victory/record-watch.bin` and read the `hle: audit` lines. The two outcomes are fixed in
advance, and so is the work each one buys:

* **`short 1`, `want 58896 got 58780`** (or any short body inside `0x1062d4000..0x106947b20`): our range read is
  the producer. `HttpRangeOnce` returns the body it received without ever comparing it to `Content-Length` or to
  `length`, and `ReadFile` copies `body.size()` and still answers TRUE, so the title is told a 58,780-byte block
  is a complete 58,896-byte one. Fix: validate the received body against the requested length in `HttpRangeOnce`
  (return false so `HttpRange`'s three-attempt retry runs), and make `ReadFile` answer FALSE with `ERROR_HANDLE_EOF`
  and a short `bytes transferred` instead of TRUE when the body is short. Then re-run and confirm the dump has
  `4c 47 49 44 00 00 00 08` at `0x8be59c`, the parser no longer rejects, and `0x9dfc18` is not reached.
* **`short 0` on every audited read**, the served heads matching the archive: the I/O layer is clean and the
  title's tail decode drops the 116 plaintext bytes after the payload. Fix is not in the loader; the next
  instrument belongs on the 64 KiB block reader's output size (what it appends after the decoded payload), and
  the loader stays out of it.

Tree md5 is `5fb59d692b187484fdc6e16e96725bee` and it is **not built** (the build was cancelled before install on
the person's stop), so the packaged `.so` is stale and must be rebuilt before any run.

**The instrument that settled this, and how to reuse it.** `~/.capy/work/xbox13/rage-tools-vi` (built at
`target/release/rage-tools-vi.exe`) turns an RPF9 package into a range map: `rage-tools-vi map <archive.rpf>`
prints `kind TAB start TAB end TAB stored_bytes TAB decoded_bytes TAB chain_start`, one row per stored range
(`front`, `zero_run`, `zlib`, `unclassified`). `anim.rpf`'s 4.4 GB cost 46 s and 259,138 rows, and filtering
`chain_start = 0x1062d4000` is what made this record's two-part layout unambiguous — the archive-level index
built once beat three runs of register archaeology. Pointing it at any of the other eleven packages costs the
same single pass per package (no index is cached and the file path is the only input), so the next suspicious
value should start with one `map` run over the package it came from, not with a breakpoint. The clone is the
public `lynxnathan/rage-tools-vi` source and rebuilds with `cargo build --release` if scratch is ever cleared; the
`anim.rpf` map this entry was read from is `~/.capy/work/xbox13/anim-map.tsv` (11 MB, one row per range).

---

### 33d. The tail never lands: the storage queue copies zlib and drops everything else (2026-12-06, 02:20 UTC)

`short 0`. With `GDK_READ_AUDIT` in place (per-call, cannot race) the window128 run produced exactly two short
bodies and both are legitimate EOF reads on the 8,880-byte `appdata0.rpf` (`want 8192 got 4784` at 0x1000,
`want 3408 got 0` at 0x22b0). No read of `anim.rpf` was short, and the content server served every one of the
record's 140 ranges. The loader's I/O is not the producer.

**The IOCP and mapped-view hypotheses are dead by import table**, which cost no build. The title imports
`CreateFileW`, `ReadFile`, `SetFilePointerEx`, `WaitForSingleObject(Ex)`, `WriteFile`, `FlushFileBuffers` and
**nothing else** from the file API: no `CreateIoCompletionPort`, no `Get/PostQueuedCompletionStatus`, no
`CreateFileMapping`/`MapViewOfFile`, no `ReadFileEx`/`ReadFileScatter`, no `GetOverlappedResult`. Its only two
`call [ReadFile]` sites (`0xf4368a`, `0xf43763`) pass `lpOverlapped = 0` on the stack (`[rsp+0x20] = 0`) and read
4 KiB synchronously. So the title has no asynchronous completion ordering for us to invert and no view to make
read-only.

**What it has is a storage queue, and there the store is dropped by our handler.** `IDStorageQueue::EnqueueRequest`
(slot 3) is how the title reads its own archives; the record's 140 ranges are its 140 queued requests — which is
also why `GDK_READ_AUDIT` saw none of them and why the request log stops after two (`counted <= 2`). The handler
decodes the descriptor as destination `+8`, length `+0x18`, source object `+0x20`, file offset `+0x28`, stored
size `+0x30`, then has **exactly one copy path**:

```
if (!copied && destination != 0 && stored != 0 && length != 0) {
    FileRange(path, file_offset, stored, &compressed, &total)   // the range read
    uncompress(expanded, length, compressed)                    // zlib only
    copied = outcome == Z_OK && expanded_size == length;
    if (copied) { memcpy(destination, expanded, length); ++Completed; }
}
++Enqueued; *result = 0; return true;                            // unconditional success
```

The record's 52 chain chunks are zlib and land — the buffer's first `0x340000` bytes are byte-identical to the
archive. The tail's 88 blocks are **not** zlib (8.00 bits/byte, no zlib header at any alignment, and it is not raw
deflate with or without the previous 32 KiB window): `uncompress` fails, `copied` stays false, nothing is written
to `destination`, and the method still returns success and increments `Enqueued`. `Completed` does not increment,
but `IDStorageStatusArray::IsComplete` answers "complete" anyway (its own comment says so), so the title is never
told. The destination keeps whatever it had: all zeros in window128, stale heap in window126 — which is exactly
the "store that never happens" the dumps show, and it explains why the head is right and the tail is not.

**The tail's stored bytes are in the archive and are the record's own:** `anim.rpf 0x1063c9510..0x106947b20`,
`0x57e610` bytes, ending in the plaintext `LGID`(8)+`LRSC`(0x58)+`CHKS`(0x14) trailer whose `CHKS` total is
`0x008be610`. The record is `[chain 0x340000][tail 0x57e610]`; the chain's part lands, the tail's does not, and the
parser then reads an unwritten section magic at `0x8be59c`.

**Fix to design before building, not to build yet:** teach `EnqueueRequest` the uncompressed case — a request
whose `stored == length` (or whose descriptor's option byte says so) is `memcpy(destination, compressed, length)`,
not `uncompress` — and make a failed expansion *not* count as a completed request, with the failure logged past
the first four. It is a semantic change in a path every archive read in the title goes through, so it wants its
own run and its own before/after dump.

---

### 33e. The uncompressed case lands the tail; the title is past the trap (2026-12-06, 02:45 UTC)

`IDStorageQueue::EnqueueRequest` now has the second copy path. The descriptor decides it in its **option word**:
`0x0` is a block the file already holds at `length` (copied straight through), `0x1` is a zlib stream (expanded as
before). The condition is `(options & 0xff) == 0 && stored == length`, so a request that disagrees with itself
takes the expand path and says so rather than being copied raw. A failed expansion is now logged with its offset,
`stored` and `length` (up to 200) instead of the first four. `Enqueued`, `Completed` and `IsComplete` are
untouched, as instructed: a plain copy does increment `Completed` because a store happened, but a failed expansion
still counts as enqueued and `IsComplete` still answers complete regardless — the counters are the next step, not
this one.

**The descriptor reading that decided it** (`GDK_STORAGE_AUDIT`, 557 requests over one 45 s run): every request
with `options 0x0` had `stored == length` and every one with `0x1` had `stored < length`, with no exception, and
the two `copied` failures were zero. Of the 149 in the record's window, 51 were compressed and **98 were plain**,
all landing.

**Evidence the record now parses** (the record-watch path runs only when the factory rejects, so its silence is the
signal):

| run | payload | trap | `vulkan::frame` | `d3d12.` HLE lines | reads at +45 s |
| --- | --- | --- | --- | --- | --- |
| window128 | none (pre-fix), audit only | **fired** | 87 | 40,254 | 755 |
| window131 | plain copy on size equality | none | **8,443** | 88,333 | 981 |
| window132 | plain copy on the option byte | none | **5,099** | 85,174 | 981 |

Reads continue while frames climb, which is the transition the content path was gating. **Not yet captured: the
record's own bytes at `0x8be59c`** — the dump lives in the rejection path, so a successful parse writes no
`record-watch.bin`. The next build should dump on the success path too (`GDK_RECORD_DUMP` at the factory call) so
the pass criterion is the bytes `4c 47 49 44 00 00 00 08` rather than the absence of a trap.

Tree: `loader.cpp` md5 `ed10602b2dd7d5ca2a66fe0a7d34ea25` (option-byte form), pre-fix `57010986309d7702abc41818d0ac9bb4`,
pre-plain-copy `~/.capy/work/xbox-shaders/loader.cpp.XBOX-13-pre-uncopied`.

---

### 33f. The size relation is the rule; the target is still black (2026-12-06, 02:50 UTC)

Window132 (option byte required alongside size) stalled the title at **8 command lists**; window131 (size alone)
submitted **5,199**. The rule is the size relation: `stored == length` copies through, `stored < length` expands.
The option word is now **logged, never obeyed**, and every request where it disagrees with the size relation is
printed under `GDK_STORAGE_AUDIT`.

**window133, with the size rule restored:** 466 audited requests, **zero disagreements** — every `options 0x0`
request had `stored == length` (289) and every `0x1` had `stored < length` (177), zero copy failures — no trap, and
**lists back to 4,708 and still climbing** (3,392 at the first sample, 48 waiting) against window131's 5,199 at the
same point. So the aggregate hides where the two rules differ: no logged request distinguishes them, yet window132
behaved differently, which means the deciding request is outside the audited set and the audit's cap is the next
thing to raise.

**The presented target is uniformly black in every sample.** 28 samples across window131/133:
`black=8294400 alpha=8294400 total=8294400 dominant=#000000`, never anything else. The title presents at ~56 fps,
runs its lists, clears, and draws nothing into the target. **The storage question is closed; the render path is the
only one left.**

**Still outstanding:** the success-path record dump — `record-watch.bin` is written only when the factory rejects,
so "no trap" remains a negative. The hook belongs at the factory call (`0x9df9d0`, buffer `r8`, size `r9d`) under
`GDK_RECORD_DUMP`.

Tree: `loader.cpp` md5 `93223613e152c9ff6943288cc264db37`; pre-plain-copy snapshot
`~/.capy/work/xbox-shaders/loader.cpp.XBOX-13-pre-uncopied`.
