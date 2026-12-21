# Freestanding substrate

The freestanding substrate is the `no_std` half of the platform/OS work
(ROADMAP Phase 14, gate G10). It now consists of:

- core-only Rust modules in `trc/src/freestanding/` that are also compiled
  into the separate `titrate_rt` runtime crate,
- a target specification at `trc/targets/x86_64-unknown-none.json` and the
  build-plan API in `trc/src/targets/mod.rs`,
- a minimal serial-output kernel at `examples/freestanding/kernel/`.

It is still not a verified bootable kernel: a real boot in QEMU has not been
run in this environment, and the kernel example installs no page tables, IDT,
timer, or driver beyond COM1. The runtime now *contains* host-tested builders
for page tables, IDT loading, exception stubs, the PIT tick counter, and a
round-robin scheduler; wiring them into a booted image is the remaining step.
It prints its handoff state over the serial port and halts.

## Layout

| Path | Role |
|---|---|
| `trc/src/freestanding/mod.rs` | Target validation, panic-strategy validation, re-exports |
| `trc/src/freestanding/runtime.rs` | Serial writer, panic handler, multiboot2 header, UEFI stub |
| `trc/src/freestanding/entry.rs` | `trc` stub entry: `_start` and `trt_entry` |
| `trc/src/freestanding/arch.rs` | Volatile read/write, MMIO, x86 port I/O, `cli`/`sti`/`pause` |
| `trc/src/freestanding/alloc.rs` | Bump allocator, scoped `Region` allocator, global allocator |
| `trc/src/freestanding/idt.rs` | 256-entry interrupt descriptor table and `install` |
| `trc/src/freestanding/isr.rs` | Exception stubs, `InterruptFrame`, handler table |
| `trc/src/freestanding/paging.rs` | 4-level page tables, mapper, identity mapping |
| `trc/src/freestanding/timer.rs` | PIT divisor/init and the atomic tick counter |
| `trc/src/freestanding/sched.rs` | Fixed-capacity round-robin scheduler |
| `trc/src/freestanding/boot.rs` | Host-side `BootChecklist` preflight |
| `trc/src/freestanding/x86_64-none.ld` | Linker script for the image |
| `trc/src/targets/mod.rs` | Structured target description and build planning |
| `trc/targets/x86_64-unknown-none.json` | Target specification JSON |
| `titrate_rt/` | `no_std` runtime crate (see below) |
| `examples/freestanding/kernel/` | Serial-output kernel example and `build.ps1` |

## Supported target triple

`validate_target` accepts exactly two triples (`SUPPORTED_TRIPLES`):

- `x86_64-unknown-none`
- `x86_64-unknown-none-elf`

Any other request is rejected by name rather than silently accepted:

- a malformed triple (`MalformedTriple`),
- a non-`x86_64` architecture (`UnsupportedArchitecture`, e.g. `aarch64`),
- a hosted OS component (`HostedTarget`, e.g. `x86_64-pc-windows-msvc`),
- a vendor other than `unknown` or an environment other than `elf`
  (`UnsupportedComponent`, e.g. `x86_64-unknown-none-uefi`).

The panic strategy must be `abort`. `-C panic=unwind` is rejected with
`UnsupportedOption` because unwinding needs personality routines and exception
tables from a hosted runtime.

For an accepted triple, `TargetSpec` reports 64-bit pointers, little-endian,
entry symbol `_start`, boot protocol `multiboot2`, and linker script
`x86_64-none.ld`.

## Target specification

`x86_64-unknown-none` is also a built-in rustc target, so a normal
`rustup target add x86_64-unknown-none` toolchain needs no JSON at all.
`trc/targets/x86_64-unknown-none.json` restates the same specification
(`llvm-target: x86_64-unknown-none`, `os: none`, `panic-strategy: abort`,
static relocation, `rust-lld`) so a custom-spec toolchain (`-Z build-std`) and
the CLI consume one description instead of re-deriving it.

`trc/src/targets/mod.rs` recognizes it:

- `target_specification(triple)` and `TargetSpec::target_specification()`
  return the JSON text for both accepted spellings;
- `TARGET_SPEC_DIR` names the directory relative to the `trc` crate root;
- `LINKER_SCRIPT_PATH` is the in-tree linker script path.

## `titrate_rt` runtime crate

`titrate_rt` is a `#![no_std]` library and a workspace member. It does not copy
the substrate: `lib.rs` compiles
`trc/src/freestanding/{runtime,alloc,arch,idt,isr,paging,timer,sched}.rs`
directly through `#[path]` attributes, so the compiler and the image share one
source of truth. `titrate_rt/src/entry.rs` is the runtime's own entry point:

- `_start` is the ELF entry symbol named by the linker script. It moves the
  multiboot2 handoff (`eax` magic, `ebx` information pointer) into the SysV
  argument registers, aligns the stack to 16 bytes, and calls `kmain`.
- `kmain(magic, info) -> !` is provided by the final image. The runtime only
  declares it.
- On `target_os = "none"` the included files also provide the panic handler,
  the global bump allocator (`HEAP_SIZE` = 4 MiB), and the multiboot2 header in
  `.multiboot`. On a hosted build all of these are cfg-gated out, so the crate
  builds as an ordinary library for the workspace.

## Compilation API

`plan_freestanding_build(triple, artifact)` in `trc/src/targets/mod.rs`
validates the triple exactly as `--target` would (panic strategy fixed to
abort) and returns a `FreestandingBuild`:

- `rustc_args()` — `--target <triple> -C panic=abort` plus `--emit=obj`
  (`ArtifactKind::Object`) or `--crate-type staticlib`
  (`ArtifactKind::StaticLib`);
- `linker_args()` — `-nostdlib -nostartfiles -nodefaultlibs
  -T trc/src/freestanding/x86_64-none.ld` for the final image link;
- `target_specification()` and `linker_script()` return the JSON and the
  linker script contents.

The CLI flag that consumes this is not wired yet. The intended follow-up is a
single line in `trc/src/main.rs`: when `--target` names a freestanding triple,
call `plan_freestanding_build` instead of the hosted pipeline (`trc --target
x86_64-unknown-none`).

## Kernel example

`examples/freestanding/kernel/` is a standalone crate (its own `[workspace]`,
depending on `titrate_rt` by path):

- `src/main.rs` defines `kmain`: it disables interrupts, rejects a bad
  multiboot2 magic, prints `titrate: kernel booted` and the information pointer
  in hex over COM1, and halts.
- `build.ps1` sets `RUSTFLAGS` to pass the linker script, builds, and prints
  the QEMU command. It requires the target's `rust-std` component
  (`rustup target add x86_64-unknown-none`) and QEMU to be installed already;
  it installs neither.

## Multiboot2 and UEFI stubs today

Multiboot2 (`runtime.rs` and `entry.rs`):

- `Multiboot2Header` is a 24-byte `repr(C, align(8))` header with magic
  `0xE85250D6`, architecture `0`, length 24, a checksum that makes the fields
  sum to zero, and a terminating end tag. It is placed in `.multiboot` with
  `#[used]` when `target_os = "none"`.
- In `trc`, `_start` (global asm) compares `eax` with the multiboot2 magic. On a
  match it moves the magic and the information pointer into argument
  registers, aligns the stack to 16 bytes, and calls `trt_entry`. On a
  mismatch it runs `cli; hlt` in a loop.
- `trt_entry(magic, info)` writes to COM1. It rejects a bad magic with
  `titrate: invalid multiboot2 magic 0x...`; otherwise it writes
  `titrate: multiboot2 stub reached; no kernel image is loaded` and halts.
  It does not parse the multiboot information structure, load a kernel, or set
  up paging.

UEFI (`runtime.rs`):

- `efi_main(image_handle, system_table)` returns `EFI_UNSUPPORTED`
  (`0x8000_0000_0000_0003`). UEFI boot is not implemented; the stub returns a
  defined unsupported status instead of pretending to initialize the runtime.
  A `x86_64-unknown-none-uefi` target is also rejected by `validate_target`.

The host-side `BootChecklist` (`boot.rs`) runs four preflight checks before
linking: the header checksum sums to zero, the header struct is 24 bytes and
8-byte aligned, the entry address (default `0x10_0000`) is 16-byte aligned, and
the target config is `_start`, 64-bit, multiboot2, abort. It validates the
image description only; it does not link or boot anything.

## What the runtime provides

- **Serial** (`runtime.rs`): `Serial<W>` formats strings, signed/unsigned
  integers (radix 2..=16), hex, booleans, and `Value` without allocating.
  `Com1` writes bytes through the x86 I/O ports `0x3F8` (data) and `0x3FD`
  (line status). If the transmit holding register is busy it returns a
  `SerialError` instead of dropping the byte. `NoSerial` returns an error for
  every write. `BufferWriter<N>` is a fixed-capacity sink for tests.
- **Panic handler** (`runtime.rs`): compiled only for `target_os = "none"`. It
  writes `titrate: panic: ` and the panic message to COM1, then halts.
- **Allocator** (`alloc.rs`): `BumpAllocator<N>` is a lock-free arena using a
  compare-and-swap cursor. When `target_os = "none"`, a
  `BumpAllocator<HEAP_SIZE>` (`HEAP_SIZE` = 4 MiB) is installed as
  `#[global_allocator]`. Deallocation is a no-op; `Region` rewinds the cursor on
  drop for scoped reuse. Overflow and exhaustion return errors or `None`, never
  wrap or overwrite.
- **IDT** (`idt.rs`): 256 empty gates by default. `set_gate` rejects CPU
  exception vectors below 32, out-of-range vectors, non-present gates, and IST
  indices above 7; `set_exception_gate` installs the exception vectors instead,
  and `present_count` reports how many gates are live. `install`/`load` emits
  `lidt` only in the freestanding x86-64 image and is `unreachable!` elsewhere.
- **Exception stubs** (`isr.rs`): one assembly stub per vector 0..32 pushes a
  uniform `InterruptFrame` (vector, error code, `rip`, `cs`, `rflags`,
  `rsp`, `ss`) and jumps to a common Rust dispatcher. Exceptions that do not
  push an error code get a zero so the frame layout is constant. The names,
  the error-code set, the frame offsets, and the `ExceptionHandlers` table are
  unit-tested on the host; the assembly is emitted only for the freestanding
  image.
- **Page tables** (`paging.rs`): `PageTableEntry` encodes address and flags
  (`PRESENT`, `WRITABLE`, `USER`, `HUGE`, `NO_EXECUTE`, ...); `indices` splits a
  virtual address into PML4/PDPT/PD/PT slots. `PageTableSet` maps, unmaps,
  translates, and identity-maps ranges over a pool of tables, allocating
  intermediate tables on demand and reporting exhaustion, duplicate mappings,
  and misaligned addresses instead of overwriting. `load_cr3` is gated to the
  freestanding image. The whole mapper is exercised on the host.
- **Timer** (`timer.rs`): `pit_divisor`/`pit_frequency` convert between hertz
  and the 8254 divisor, and `pit_init` programs channel 0 only in the
  freestanding image. `TickCounter` is an atomic counter with millisecond and
  second conversions; `TIMER_TICKS` and `on_timer_interrupt` are what the timer
  IRQ advances.
- **Scheduler** (`sched.rs`): `Scheduler<C, N>` is a fixed-capacity round-robin
  task list over opaque `Copy` contexts, with `spawn`, `yield_now`, and
  `exit_current`. It performs no context switch itself; the caller saves and
  restores the context it stored. Fully host-tested.
- **Arch primitives** (`arch.rs`): volatile read/write, overflow-checked MMIO
  helpers, x86 byte port I/O, and `cli`/`sti`/`pause`, each with a non-x86
  fallback.

## Boot in QEMU: what works and what remains

Working now:

- the target triple is validated and described, with a matching target JSON;
- `titrate_rt` builds as a `no_std` runtime with `_start`, a panic handler, a
  bump allocator, serial output, and the multiboot2 header;
- the kernel example is set up to build an ELF image for `x86_64-unknown-none`
  with the shipped linker script (not built here: the target's `rust-std`
  component is not installed in this environment).

Still needed for a verified boot (G10):

1. **Run the boot.** `qemu-system-x86_64` is not installed here, so
   `qemu-system-x86_64 -kernel <elf> -serial stdio -display none` has not been
   executed. The expected output is `titrate: kernel booted` and the
   information pointer.
2. **Clear `.bss` and set a stack in `_start`.** QEMU's ELF loader zero-fills
   `.bss` and provides a stack, but a generic multiboot2 loader need not, so
   the entry should not depend on it.
3. **Wire the substrate into a booted image.** Page tables, IDT loading,
   exception stubs, the PIT timer, and the scheduler now exist and are tested
   on the host; the kernel still has to install the IDT, load page tables into
   `CR3`, enable the timer IRQ, and run a first task, which can only be
   verified on real hardware or QEMU. See `docs/plans/kernel-substrate.md`.
4. **Wire `--target` in the CLI** to `plan_freestanding_build`.

Until the boot is verified, the substrate is exercised only by host-side unit
tests: `cargo test --lib` covers target validation, target-specification and
build-plan contents, serial formatting, allocator behavior, the IDT layouts,
the multiboot2 header checksum, the UEFI stub's unsupported status, and the
page-table mapper, interrupt-frame layout, PIT math, tick counter, and
scheduler in `titrate_rt`.
