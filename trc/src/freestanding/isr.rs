//! CPU exception entry stubs and the interrupt frame they hand to Rust.
//!
//! Each of the 32 x86-64 exception vectors gets a small assembly stub. The CPU
//! pushes an error code for some exceptions and not others, so the stubs for
//! the others push a zero first; every stub then pushes its vector. The result
//! is one uniform [`InterruptFrame`] on the stack, which the common stub passes
//! to [`exception_dispatch`].
//!
//! Only the table-driven parts (names, error-code set, frame layout, handler
//! registry) are host-testable. The assembly is emitted only for the
//! freestanding image and has not been run on hardware here.

/// Number of CPU exception vectors.
pub const EXCEPTION_COUNT: usize = 32;

/// The register state an exception stub leaves on the stack.
///
/// Field order matches the stack from the lowest address upward: the stub
/// pushes `vector` last, after `error_code` (or a fake zero), which the CPU
/// pushed below `rip`. `rsp` and `ss` are only present when the fault crossed a
/// privilege boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct InterruptFrame {
    /// Exception vector that was raised.
    pub vector: u64,
    /// CPU error code, or zero for exceptions that do not push one.
    pub error_code: u64,
    /// Instruction pointer at the fault.
    pub rip: u64,
    /// Code segment at the fault.
    pub cs: u64,
    /// Flags at the fault.
    pub rflags: u64,
    /// Stack pointer, present only on a privilege change.
    pub rsp: u64,
    /// Stack segment, present only on a privilege change.
    pub ss: u64,
}

impl InterruptFrame {
    /// The vector as a table index, if it is in range.
    pub fn vector_index(&self) -> Option<usize> {
        let vector = self.vector as usize;
        (vector < EXCEPTION_COUNT).then_some(vector)
    }

    /// Human-readable name of the exception.
    pub fn name(&self) -> &'static str {
        exception_name(self.vector as u8)
    }
}

/// Names of the 32 architectural exceptions. Unknown vectors are `Unknown`.
pub fn exception_name(vector: u8) -> &'static str {
    match vector {
        0 => "divide error",
        1 => "debug",
        2 => "non-maskable interrupt",
        3 => "breakpoint",
        4 => "overflow",
        5 => "bound range exceeded",
        6 => "invalid opcode",
        7 => "device not available",
        8 => "double fault",
        9 => "coprocessor segment overrun",
        10 => "invalid TSS",
        11 => "segment not present",
        12 => "stack-segment fault",
        13 => "general protection fault",
        14 => "page fault",
        15 => "reserved",
        16 => "x87 floating-point exception",
        17 => "alignment check",
        18 => "machine check",
        19 => "SIMD floating-point exception",
        20 => "virtualization exception",
        21 => "control protection exception",
        22..=27 => "reserved",
        28 => "hypervisor injection exception",
        29 => "VMM communication exception",
        30 => "security exception",
        31 => "reserved",
        _ => "Unknown",
    }
}

/// Whether the CPU pushes an error code for `vector` before the stub runs.
pub fn has_error_code(vector: u8) -> bool {
    matches!(vector, 8 | 10 | 11 | 12 | 13 | 14 | 17 | 21 | 29 | 30)
}

/// A Rust function that handles one exception.
pub type ExceptionHandler = fn(&InterruptFrame);

/// Why a handler could not be registered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandlerError(u8);

impl HandlerError {
    /// Offending vector.
    pub fn vector(self) -> u8 {
        self.0
    }
}

/// A fixed table of per-vector handlers, one slot per architectural exception.
#[derive(Clone, Copy)]
pub struct ExceptionHandlers {
    handlers: [Option<ExceptionHandler>; EXCEPTION_COUNT],
}

impl ExceptionHandlers {
    /// An empty table.
    pub const fn new() -> Self {
        Self {
            handlers: [None; EXCEPTION_COUNT],
        }
    }

    /// Register `handler` for `vector`.
    pub fn set(&mut self, vector: u8, handler: ExceptionHandler) -> Result<(), HandlerError> {
        let slot = self
            .handlers
            .get_mut(vector as usize)
            .ok_or(HandlerError(vector))?;
        *slot = Some(handler);
        Ok(())
    }

    /// Handler registered for `vector`, if any.
    pub fn get(&self, vector: u8) -> Option<ExceptionHandler> {
        self.handlers.get(vector as usize).copied().flatten()
    }

    /// Run the handler for the frame's vector.
    ///
    /// Returns `false` without calling anything when the vector is out of
    /// range or has no handler, so the caller can fall back to a fault dump.
    pub fn dispatch(&self, frame: &InterruptFrame) -> bool {
        match self.get(frame.vector as u8) {
            Some(handler) => {
                handler(frame);
                true
            }
            None => false,
        }
    }
}

impl Default for ExceptionHandlers {
    fn default() -> Self {
        Self::new()
    }
}

/// Report an unhandled exception and halt.
///
/// The freestanding stubs call this; a real kernel would replace the handler
/// table instead of halting.
pub fn default_exception_handler(frame: &InterruptFrame) -> ! {
    let _ = (frame.vector, frame.error_code, frame.rip, frame.name());
    halt()
}

/// Halt the CPU forever.
fn halt() -> ! {
    #[cfg(target_arch = "x86_64")]
    loop {
        // SAFETY: `hlt` only stops the CPU until the next interrupt.
        unsafe { core::arch::asm!("hlt", options(nostack)) };
    }

    #[cfg(not(target_arch = "x86_64"))]
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(all(target_os = "none", target_arch = "x86_64"))]
mod stubs {
    extern "C" {
        fn isr_0();
        fn isr_1();
        fn isr_2();
        fn isr_3();
        fn isr_4();
        fn isr_5();
        fn isr_6();
        fn isr_7();
        fn isr_8();
        fn isr_9();
        fn isr_10();
        fn isr_11();
        fn isr_12();
        fn isr_13();
        fn isr_14();
        fn isr_15();
        fn isr_16();
        fn isr_17();
        fn isr_18();
        fn isr_19();
        fn isr_20();
        fn isr_21();
        fn isr_22();
        fn isr_23();
        fn isr_24();
        fn isr_25();
        fn isr_26();
        fn isr_27();
        fn isr_28();
        fn isr_29();
        fn isr_30();
        fn isr_31();
    }

    /// Entry address of the stub for `vector`.
    pub fn stub_address(vector: u8) -> Option<u64> {
        let stubs: [unsafe extern "C" fn(); EXCEPTION_COUNT] = [
            isr_0, isr_1, isr_2, isr_3, isr_4, isr_5, isr_6, isr_7, isr_8, isr_9, isr_10, isr_11,
            isr_12, isr_13, isr_14, isr_15, isr_16, isr_17, isr_18, isr_19, isr_20, isr_21, isr_22,
            isr_23, isr_24, isr_25, isr_26, isr_27, isr_28, isr_29, isr_30, isr_31,
        ];
        stubs.get(vector as usize).map(|stub| *stub as usize as u64)
    }

    macro_rules! exception_stub {
        ($name:ident, $vector:literal, error) => {
            core::arch::global_asm!(
                ".intel_syntax noprefix",
                concat!(
                    ".global ", stringify!($name), "\n",
                    ".type ", stringify!($name), ", @function\n",
                    stringify!($name), ":\n",
                    // The CPU already pushed the error code.
                    "push ", stringify!($vector), "\n",
                    "jmp exception_common\n",
                    ".size ", stringify!($name), ", . - ", stringify!($name), "\n",
                ),
                ".att_syntax prefix",
            );
        };
        ($name:ident, $vector:literal, no_error) => {
            core::arch::global_asm!(
                ".intel_syntax noprefix",
                concat!(
                    ".global ", stringify!($name), "\n",
                    ".type ", stringify!($name), ", @function\n",
                    stringify!($name), ":\n",
                    // Uniform frame: fake error code, then the vector.
                    "push 0\n",
                    "push ", stringify!($vector), "\n",
                    "jmp exception_common\n",
                    ".size ", stringify!($name), ", . - ", stringify!($name), "\n",
                ),
                ".att_syntax prefix",
            );
        };
    }

    exception_stub!(isr_0, 0, no_error);
    exception_stub!(isr_1, 1, no_error);
    exception_stub!(isr_2, 2, no_error);
    exception_stub!(isr_3, 3, no_error);
    exception_stub!(isr_4, 4, no_error);
    exception_stub!(isr_5, 5, no_error);
    exception_stub!(isr_6, 6, no_error);
    exception_stub!(isr_7, 7, no_error);
    exception_stub!(isr_8, 8, error);
    exception_stub!(isr_9, 9, no_error);
    exception_stub!(isr_10, 10, error);
    exception_stub!(isr_11, 11, error);
    exception_stub!(isr_12, 12, error);
    exception_stub!(isr_13, 13, error);
    exception_stub!(isr_14, 14, error);
    exception_stub!(isr_15, 15, no_error);
    exception_stub!(isr_16, 16, no_error);
    exception_stub!(isr_17, 17, error);
    exception_stub!(isr_18, 18, no_error);
    exception_stub!(isr_19, 19, no_error);
    exception_stub!(isr_20, 20, no_error);
    exception_stub!(isr_21, 21, error);
    exception_stub!(isr_22, 22, no_error);
    exception_stub!(isr_23, 23, no_error);
    exception_stub!(isr_24, 24, no_error);
    exception_stub!(isr_25, 25, no_error);
    exception_stub!(isr_26, 26, no_error);
    exception_stub!(isr_27, 27, no_error);
    exception_stub!(isr_28, 28, no_error);
    exception_stub!(isr_29, 29, error);
    exception_stub!(isr_30, 30, error);
    exception_stub!(isr_31, 31, no_error);

    core::arch::global_asm!(
        r#"
.intel_syntax noprefix
.extern exception_dispatch
.global exception_common
.type exception_common, @function
exception_common:
    mov rdi, rsp
    and rsp, -16
    call exception_dispatch
    ud2
.size exception_common, . - exception_common
.att_syntax prefix
"#
    );
}

#[cfg(all(target_os = "none", target_arch = "x86_64"))]
pub use stubs::stub_address;

/// Entry address of the stub for `vector`, when assembly stubs are built.
#[cfg(not(all(target_os = "none", target_arch = "x86_64")))]
pub fn stub_address(_vector: u8) -> Option<u64> {
    None
}

/// Rust side of the common exception stub.
///
/// # Safety
///
/// `frame` must point at a valid [`InterruptFrame`] the stub just pushed.
#[cfg(all(target_os = "none", target_arch = "x86_64"))]
#[no_mangle]
pub unsafe extern "C" fn exception_dispatch(frame: *mut InterruptFrame) -> ! {
    // SAFETY: the stub passes its own stack pointer, which holds the frame.
    let frame = unsafe { &*frame };
    default_exception_handler(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_is_the_exact_stack_layout() {
        assert_eq!(core::mem::size_of::<InterruptFrame>(), 7 * 8);
        assert_eq!(core::mem::align_of::<InterruptFrame>(), 8);
        assert_eq!(core::mem::offset_of!(InterruptFrame, vector), 0);
        assert_eq!(core::mem::offset_of!(InterruptFrame, error_code), 8);
        assert_eq!(core::mem::offset_of!(InterruptFrame, rip), 16);
        assert_eq!(core::mem::offset_of!(InterruptFrame, cs), 24);
        assert_eq!(core::mem::offset_of!(InterruptFrame, rflags), 32);
        assert_eq!(core::mem::offset_of!(InterruptFrame, rsp), 40);
        assert_eq!(core::mem::offset_of!(InterruptFrame, ss), 48);
    }

    fn frame(vector: u64) -> InterruptFrame {
        InterruptFrame {
            vector,
            error_code: 0,
            rip: 0x1000,
            cs: 0x08,
            rflags: 0x202,
            rsp: 0x9000,
            ss: 0x10,
        }
    }

    #[test]
    fn every_exception_has_a_stable_name() {
        assert_eq!(exception_name(0), "divide error");
        assert_eq!(exception_name(13), "general protection fault");
        assert_eq!(exception_name(14), "page fault");
        assert_eq!(exception_name(21), "control protection exception");
        assert_eq!(exception_name(30), "security exception");
        assert_eq!(exception_name(31), "reserved");
        assert_eq!(exception_name(200), "Unknown");
        for vector in 0..EXCEPTION_COUNT as u8 {
            assert!(!exception_name(vector).is_empty());
            assert_ne!(exception_name(vector), "Unknown");
        }
    }

    #[test]
    fn error_code_vectors_match_the_architecture() {
        const WITH_ERROR: [u8; 10] = [8, 10, 11, 12, 13, 14, 17, 21, 29, 30];
        for vector in 0..EXCEPTION_COUNT as u8 {
            assert_eq!(
                has_error_code(vector),
                WITH_ERROR.contains(&vector),
                "vector {vector}"
            );
        }
        assert!(!has_error_code(0));
        assert!(!has_error_code(31));
    }

    #[test]
    fn frame_decodes_its_vector() {
        let page_fault = frame(14);
        assert_eq!(page_fault.vector_index(), Some(14));
        assert_eq!(page_fault.name(), "page fault");
        assert_eq!(frame(32).vector_index(), None);
    }

    fn record(frame: &InterruptFrame) {
        // The handler receives the same frame the CPU pushed.
        assert_eq!(frame.rip, 0x1000);
        assert_eq!(frame.error_code, 0);
    }

    #[test]
    fn handlers_are_registered_and_dispatched_by_vector() {
        let mut handlers = ExceptionHandlers::new();
        assert!(!handlers.dispatch(&frame(14)));
        handlers.set(14, record).expect("14 is an exception vector");
        assert!(handlers.get(14).is_some());
        assert!(handlers.get(13).is_none());
        assert!(handlers.dispatch(&frame(14)));
        assert!(handlers.set(32, record).is_err());
        assert_eq!(handlers.set(32, record).unwrap_err().vector(), 32);
    }
}
