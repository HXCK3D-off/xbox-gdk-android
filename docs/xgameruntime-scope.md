# What stands between the port and a frame

Written after the night that found the loader lying about Xbox Live, and it is
deliberately a scope rather than a plan. Nothing here is implemented.

## The finding

**The title has no offline path.** Its Xbox Live runtime initialisation is a hard
requirement: the result is tested and a failure goes to the title's own error
helper, which reports and executes a deliberate `int3`. Told the truth about the
absence of a runtime, the title stops at **36,733 calls**; told the success this
loader used to give unconditionally, the same code ran ~1,000,000 calls and paced
for thousands of frames without ever drawing.

The conclusion was reached through three corrections, kept here because the
reasoning matters as much as the answer:

1. The handler reported `-> 0` and returned `E_NOTIMPL` (a log/code mismatch, now
   fixed).
2. "The title ignores the HRESULT at the call site" was wrong: `jmp` does not
   clobber `eax`, and the value is tested four instructions later.
3. "The failure is not fatal" was therefore withdrawn again — it is fatal, but by
   a branch, not by a check at the call.

## 1. What the initialisation must produce

`xgameruntime.dll!InitializeApiImplEx2` is resolved through `GetProcAddress` and
called at `0x55E2CC5`. Its result is tested at `0x55E2D07` (`test eax,eax; js`).
The failure branch goes to `0x55E2D58` and ends in the error helper `0x5A91BD0`,
called from `0x56A1E55` with the image base, a null and a message pointer.

**The success branch is mapped now.** What the title actually does when the call
returns `>= 0`:

```
0x55E2D0B  cmp qword [146E04EC8h],0
0x55E2D13  jne 0x55E2D43          ; a context pointer already set -> accept
0x55E2D15  test rbp,rbp
0x55E2D18  je  0x55E2D43          ; or the caller had none -> accept
0x55E2D1A  mov rax,[146E04ED8h]
0x55E2D21  test rax,rax
0x55E2D24  je  0x55E2D2Bh
0x55E2D26  call 0x56A2070         ; second initialisation, only if [146E04ED8h]
0x55E2D2B  ... mov ebx,89240100h  ; and then an error code, not success
0x55E2D43  mov byte [146E04E88h],1
0x55E2D4A  mov [146E04E89h],sil
0x55E2D51  jmp 0x55E2D58          ; returns ebx = 0
0x55E2D58  lea rcx,[146E04E80h]; call [rva 6793B00h]   ; the state lock
```

So the title's own notion of "initialised" is **two bytes**, `[146E04E88h] = 1`
and `[146E04E89h] = sil`, inside the state block at `146E04E80h`, and it is set
when either `[146E04EC8h]` already holds a context or the caller passed none
(`rbp == 0`). Anything else returns `0x89240100` with a message at `14678EE10h`.

**What that means for the work item:** the initialisation does not have to build a
live graph of state to be *accepted* — it has to leave `[146E04EC8h]` set, or be
called with `rbp == 0`, and set the ready byte. Whether the *pump* then finds its
interface is a different question, and it is the second hole below.


## 2. What the pump needs — retracted, with the reading that replaced it

The section that stood here said the per-frame path "dispatches the name
`XblInitialize` against an interface at `object + 0xD0`", that nothing in the
title binds that slot, and that "the layer must provide the interface". **That
was wrong, and the disassembly says so at instruction level.** It is retracted
here rather than deleted, because a wrong record is worse than an open hole: the
next session would build on it.

What `rva 0x1B332B0` actually is: the out-of-line compiled form of
`std::operator<<(std::basic_ostream<char>&, const char*)`, instantiated into the
title's own code. It has 131 `call rel32` references and no vftable reference;
the pointer in `rdx` is measured with `strlen` and forwarded, never compared,
hashed or used as a key. The two calls the earlier reading took for "interface
slots" are the streambuf's own virtuals:

- `call [rdx+8]` at `0x1B332EA` is `basic_streambuf::_Lock()`, and its `rax` is
  dead — `mov rax,[rsi]` at `0x1B332ED` overwrites it.
- `call [rax+48h]` at `0x1B3336A` is `basic_streambuf::xsputn(text, length)`, and
  its return is compared against the length the `strlen` produced; a short write
  sets `badbit` and the insert still returns the stream.
- `[rsi+rax+28h]`, cleared at `0x1B3338D`, is `_Mwidth`; `+0x48` is `_Mystrbuf`;
  `+0x10` is `_Mystate`, `+0x18` the format flags, `+0x20` precision, `+0x50` the
  tie, `+0x58` the fill byte.

The "name" `XblInitialize` (`rva 0x678DAB0`) is the *text of a trace message*.
`0x1455EA1B0` formats it into a libHttpClient trace record — `int level = 5` at
`record+0`, a `std::string`, and a `basic_iostream` over an embedded title
streambuf at `record+0x40` — and then publishes that record only if a listener
is registered (it walks `0x1614610` and checks
`libHttpClient.GDK.dll!HCSettingsGetTraceLevel`). Nothing resolves or registers
`XblInitialize`; nothing was ever missing.

**What the frame path does instead.** The per-frame work reaches
`CommandQueue` slot 32 (`call [rax+100h]` at `0x24824C1`) with an array of
`0x48`-byte plane descriptors, and slot 35 (`call [rax+118h]` at `0x2482689`)
with one plane taken from the title's own array and the display object it got at
device slot 80. Those are the presents. Everything after them — device slot 81
frame statistics, the ring function at `0x24826A0` — is bookkeeping around them.

**What that leaves for this layer.** The initialisation is accepted when the
title's two ready bytes are set, which happens when the runtime answers S_OK
with real state behind it; the frame path then runs. What the title needs from
the layer is what it actually calls: the exports it imports, the D3D12 objects it
drives, and a present that reaches the display. It never needed a name-keyed
interface, and building one would have been work on a path the title does not
take.

## 3. What is already proven

The title's D3D12 startup works today, and did so even under the lie:

| evidence | value |
|---|---|
| device creation | `D3D12XboxCreateDevice` accepted |
| root signatures | `D3D12SerializeVersionedRootSignature`, 1,811 `RootSignature` calls |
| pipeline states | **7,979** |
| command lists | **833** calls across **27** slots |
| swap chain | 3120x1440, `R8G8B8A8_UNORM`, `present_mode=FIFO`, 4 images |

So the backend question — "can this host submit the title's work" — is not what
blocks a frame. Nothing the title records is ever submitted, because the pump
that would record frame work never leaves its initialisation.

## 4. Size

**Days, for one thread.** The corrected shape, now that the binding question is
answered: the layer is an **interface the pump calls by name**, not a runtime that
paints state into a slot. The title builds the object, installs the descriptor
naming offset `0x88`, and never writes the region — so the interface is ours to
provide and ours to keep honest.

Two pieces:

1. An object answering `"XblInitialize"`, with the two entry points the dispatcher
   uses (`[vtable+8]` and `[vtable+0x48]` taking `(interface, name, length)`).
2. A genuinely successful `InitializeApiImplEx2`, whose acceptance is bounded by
   two ready bytes (`[146E04E88h]` and `[146E04E89h]`) — see section 1.

The estimate is bounded the same way: if the interface is what the pump needs and
the init's acceptance is the two bytes, this is days. It becomes weeks only if the
title turns out to read more of the runtime's state after the init succeeds, which
is now the one open risk rather than the shape of the work.

## What is deliberately not proposed

A stub that reports success for the initialisation is what caused the wasted
days. The one thing this scope must not contain is a second version of it: any
implementation has to produce state the title actually reads, or it is the same
lie with more code behind it.
