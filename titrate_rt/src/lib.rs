//! Minimal `no_std` runtime for Titrate freestanding images.
//!
//! The core-only building blocks live in `trc/src/freestanding/` and are
//! compiled into this crate directly, so the compiler and the image share one
//! source of truth instead of a drifting copy:
//!
//! - [`runtime`]: serial formatting, COM1, panic handler, multiboot2 header,
//! - [`alloc`]: bump allocator and the global allocator,
//! - [`arch`]: volatile access, MMIO, x86 port I/O, interrupt flags,
//! - [`idt`]: interrupt descriptor table,
//! - [`isr`]: exception stubs, interrupt frame, handler table,
//! - [`paging`]: 4-level page tables and the address-space mapper,
//! - [`timer`]: PIT setup and the tick counter,
//! - [`sched`]: round-robin task scheduling,
//! - [`entry`]: `_start`, the multiboot2 handoff into the kernel's `kmain`.
//!
//! On a hosted build (the `trc` workspace builds this crate for the host)
//! nothing hardware-specific is emitted: the panic handler, global allocator
//! and `_start` are gated on `target_os = "none"` inside the included files.

#![no_std]

#[path = "../../trc/src/freestanding/arch.rs"]
pub mod arch;

#[path = "../../trc/src/freestanding/alloc.rs"]
pub mod alloc;

#[path = "../../trc/src/freestanding/idt.rs"]
pub mod idt;

#[path = "../../trc/src/freestanding/isr.rs"]
pub mod isr;

#[path = "../../trc/src/freestanding/paging.rs"]
pub mod paging;

#[path = "../../trc/src/freestanding/runtime.rs"]
pub mod runtime;

#[path = "../../trc/src/freestanding/sched.rs"]
pub mod sched;

#[path = "../../trc/src/freestanding/timer.rs"]
pub mod timer;

pub mod entry;

pub use alloc::{BumpAllocator, Region, Resettable, HEAP_SIZE};
pub use arch::{
    interrupts_disable, interrupts_enable, mmio_read, mmio_write, pause, port_in_u8, port_out_u8,
    read_volatile, write_volatile,
};
pub use idt::{Idt, IdtEntry, IdtError};
pub use isr::{ExceptionHandler, ExceptionHandlers, InterruptFrame};
pub use paging::{MapError, PageTable, PageTableEntry, PageTableSet};
pub use runtime::{BufferWriter, Com1, NoSerial, Serial, SerialError, SerialWriter};
pub use sched::{SchedError, Scheduler, TaskId};
pub use timer::{TickCounter, TIMER_TICKS};
