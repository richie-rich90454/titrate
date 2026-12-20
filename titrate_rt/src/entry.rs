//! Multiboot2 entry point.
//!
//! The linker script names `_start` as the ELF entry symbol. Multiboot2 hands
//! over the boot magic in `eax` and the information-structure pointer in
//! `ebx`; `_start` moves them into the SysV argument registers and calls the
//! kernel's `kmain`, which the final image must define.
//!
//! The stack is aligned to 16 bytes before the call so `kmain` sees the
//! alignment the x86-64 ABI requires. If `kmain` ever returns, the stub
//! disables interrupts and halts.

/// Kernel entry provided by the image that links this runtime.
#[cfg(all(target_os = "none", target_arch = "x86_64"))]
extern "C" {
    fn kmain(magic: u32, info: *const u8) -> !;
}

#[cfg(all(target_os = "none", target_arch = "x86_64"))]
core::arch::global_asm!(
    r#"
.intel_syntax noprefix
.global _start
.type _start, @function
_start:
    mov edi, eax
    mov rsi, rbx
    and rsp, -16
    call kmain
2:
    cli
    hlt
    jmp 2b
.size _start, . - _start
.att_syntax prefix
"#
);
