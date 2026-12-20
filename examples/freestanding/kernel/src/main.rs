//! Minimal serial-output kernel for `x86_64-unknown-none`.
//!
//! QEMU's multiboot2 loader transfers control to `_start` in `titrate_rt`,
//! which calls [`kmain`] with the handoff registers. The kernel prints the
//! handoff state over COM1 and halts. It installs no page tables, IDT, or
//! scheduler; those are the remaining G10 steps.

#![no_std]
#![no_main]

use titrate_rt::arch::interrupts_disable;
use titrate_rt::runtime::{halt, Com1, Serial, MULTIBOOT2_MAGIC};

/// Kernel entry, called by the runtime's `_start`.
#[no_mangle]
pub extern "C" fn kmain(magic: u32, info: *const u8) -> ! {
    // SAFETY: the kernel halts below and never returns to code that expects
    // interrupts enabled.
    unsafe { interrupts_disable() };

    let mut serial = Serial::new(Com1);
    if magic != MULTIBOOT2_MAGIC {
        let _ = serial.write_str("titrate: bad multiboot2 magic 0x");
        let _ = serial.write_hex(magic as u64);
        let _ = serial.write_str("\r\n");
        halt();
    }

    let _ = serial.write_line("titrate: kernel booted");
    let _ = serial.write_str("titrate: multiboot2 info at 0x");
    let _ = serial.write_hex(info as u64);
    let _ = serial.write_str("\r\n");
    halt()
}
