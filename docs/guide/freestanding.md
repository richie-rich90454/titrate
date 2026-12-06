# Freestanding substrate

The freestanding substrate is the `no_std` half of the platform/OS work
(ROADMAP Phase 14, gate G10). It is a set of core-only Rust modules inside the
`trc` library plus host-side validation of a `--target` request. It is not yet
a bootable kernel: the stub reports its state over the serial port and halts.

Everything below is implemented in `trc/src/freestanding/`:

| File | Role |
|---|---|
| `mod.rs` | Target validation, panic-strategy validation, re-exports |
| `runtime.rs` | Serial writer, panic handler, `_start`, multiboot2 header, UEFI stub |
| `arch.rs` | Volatile read/write, MMIO, x86 port I/O, `cli`/`sti`/`pause` |
| `alloc.rs` | Bump allocator, scoped `Region` allocator, global allocator |
| `idt.rs` | 256-entry interrupt descriptor table |
| `x86_64-none.ld` | Linker script for the image |

Structured target description lives in `trc/src/targets/mod.rs`.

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

## Multiboot2 and UEFI stubs today

Multiboot2 (`runtime.rs`):

- `Multiboot2Header` is a 24-byte `repr(C, align(8))` header with magic
  `0xE85250D6`, architecture `0`, length 24, a checksum that makes the fields
  sum to zero, and a terminating end tag. It is placed in `.multiboot` with
  `#[used]` when `target_os = "none"`.
- `_start` (global asm) compares `eax` with the multiboot2 magic. On a match it
  moves the magic and the information pointer into argument registers, aligns
  the stack to 16 bytes, and calls `trt_entry`. On a mismatch it runs `cli;
  hlt` in a loop.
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
  indices above 7. `load` emits `lidt` only in the freestanding x86-64 image and
  is `unreachable!` elsewhere.
- **Arch primitives** (`arch.rs`): volatile read/write, overflow-checked MMIO
  helpers, x86 byte port I/O, and `cli`/`sti`/`pause`, each with a non-x86
  fallback.

## Boot in QEMU

> **Status: not yet bootable.** No bootable kernel image is produced today.
> There is no `titrate_rt` crate, no target JSON, and no build pipeline that
> emits an ELF kernel; the CLI does not wire `--target` into a freestanding
> build. The substrate above is compiled as part of the hosted `trc` library,
> with the hardware paths gated behind `target_os = "none"`. Booting in QEMU is
> the remaining G10 step.

The intended procedure, once the `titrate_rt` crate exists, follows the module
documentation in `runtime.rs`:

1. Create a `#![no_std]` crate named `titrate_rt` with `panic = "abort"` and
   copy `runtime.rs`, `alloc.rs`, `arch.rs`, and `idt.rs` into it.
2. Build for the freestanding triple:
   ```
   cargo build -Z build-std=core --target x86_64-unknown-none \
       -C panic=abort -C link-arg=-nostdlib -C link-arg=-nostartfiles \
       -C link-arg=-nodefaultlibs \
       -C link-arg=-Ttrc/src/freestanding/x86_64-none.ld
   ```
3. Boot the resulting ELF in QEMU (multiboot2 is loaded via `-kernel`):
   ```
   qemu-system-x86_64 -kernel target/x86_64-unknown-none/debug/titrate_rt \
       -serial stdio -display none
   ```

These commands are the plan, not a verified recipe: the build needs a
nightly `-Z build-std`, a `titrate_rt` crate, and a target specification that
do not exist in the tree yet. Do not run them expecting a boot until G10 lands.

Until then the substrate is exercised only by host-side unit tests:
`cargo test --lib` covers target validation, serial formatting, allocator
behavior, the IDT layouts, the multiboot2 header checksum, and the UEFI stub's
unsupported status.
