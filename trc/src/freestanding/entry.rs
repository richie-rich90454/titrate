//! Multiboot2 entry stub for the hosted `trc` library.
//!
//! `_start` is the ELF entry symbol named by the linker script. It forwards
//! the multiboot2 handoff (magic in `eax`, information pointer in `ebx`) to
//! [`trt_entry`], which reports the stub state over COM1 and halts. A real
//! kernel links `titrate_rt` instead, whose `_start` calls the kernel's
//! `kmain`.

use super::runtime::{halt, Com1, Serial, MULTIBOOT2_MAGIC};

/// Entry called by `_start` after it validates the multiboot2 magic.
///
/// `info` is the physical address of the multiboot2 information structure.
/// The stub does not parse it, because no kernel image is loaded yet.
#[no_mangle]
pub extern "C" fn trt_entry(magic: u32, info: *const u8) -> ! {
    let mut serial = Serial::new(Com1);
    let _ = info;
    if magic != MULTIBOOT2_MAGIC {
        let _ = serial.write_str("titrate: invalid multiboot2 magic 0x");
        let _ = serial.write_hex(magic as u64);
        let _ = serial.write_str("\r\n");
        halt();
    }
    let _ = serial.write_line("titrate: multiboot2 stub reached; no kernel image is loaded");
    halt()
}

#[cfg(all(target_os = "none", target_arch = "x86_64"))]
core::arch::global_asm!(
    r#"
.intel_syntax noprefix
.global _start
.type _start, @function
_start:
    cmp eax, 0xe85250d6
    jne 2f
    mov esi, eax
    mov rdi, rbx
    and rsp, -16
    call trt_entry
2:
    cli
    hlt
    jmp 2b
.size _start, . - _start
.att_syntax prefix
"#
);
