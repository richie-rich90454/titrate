//! Programmable interval timer (PIT) setup and a monotonic tick counter.
//!
//! The counter is a plain atomic, so ticking and reading it are host-testable;
//! only programming the PIT hardware is gated to the freestanding x86-64
//! image. The counter is advanced by the timer interrupt handler, not by the
//! hardware itself.

use core::sync::atomic::{AtomicU64, Ordering};

/// Input clock of the 8254 PIT, in hertz.
pub const PIT_BASE_FREQUENCY: u32 = 1_193_182;
/// Channel 0 data port (the one wired to the timer interrupt).
pub const PIT_CHANNEL0_PORT: u16 = 0x40;
/// Mode/command port.
pub const PIT_COMMAND_PORT: u16 = 0x43;
/// Channel 0, access low then high byte, mode 3 (square wave), binary.
pub const PIT_MODE_SQUARE_WAVE: u8 = 0x36;
/// Tick rate used when the caller does not choose one (100 Hz, 10 ms).
pub const DEFAULT_TICK_HZ: u32 = 100;

/// Divisor that programs `frequency_hz` on channel 0, or `None` for zero.
///
/// The divisor is truncated, so the effective frequency is at least the
/// request, and clamped to the hardware's `1..=65536` range; a divisor of
/// 65536 is encoded as `0`, as the PIT expects.
pub fn pit_divisor(frequency_hz: u32) -> Option<u16> {
    if frequency_hz == 0 {
        return None;
    }
    let divisor =
        ((PIT_BASE_FREQUENCY as u64) / frequency_hz as u64).clamp(1, 65536);
    Some(if divisor == 65536 { 0 } else { divisor as u16 })
}

/// Frequency the PIT actually produces for `divisor` (`0` means 65536).
pub fn pit_frequency(divisor: u16) -> u32 {
    let divisor = if divisor == 0 { 65536 } else { divisor as u64 };
    (PIT_BASE_FREQUENCY as u64 / divisor) as u32
}

/// Program channel 0 to `frequency_hz`, returning the effective frequency.
///
/// # Safety
///
/// Port I/O is privileged; call this from the kernel at privilege level 0 and
/// mask interrupts until the IDT has a timer gate.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn pit_init(frequency_hz: u32) -> Option<u32> {
    let divisor = pit_divisor(frequency_hz)?;
    // SAFETY: guaranteed by the caller.
    unsafe {
        outb(PIT_COMMAND_PORT, PIT_MODE_SQUARE_WAVE);
        outb(PIT_CHANNEL0_PORT, (divisor & 0xFF) as u8);
        outb(PIT_CHANNEL0_PORT, (divisor >> 8) as u8);
    }
    Some(pit_frequency(divisor))
}

/// PIT programming is only available in the freestanding x86-64 image.
///
/// # Safety
/// Writes the PIT I/O ports; call only from kernel code that owns the timer.
#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
pub unsafe fn pit_init(_frequency_hz: u32) -> Option<u32> {
    None
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
unsafe fn outb(port: u16, value: u8) {
    // SAFETY: the caller guarantees the port is usable at this privilege level.
    unsafe {
        core::arch::asm!(
            "out dx, al",
            in("dx") port,
            in("al") value,
            options(nostack, preserves_flags)
        );
    }
}

/// A monotonic count of timer ticks.
#[derive(Debug)]
pub struct TickCounter {
    ticks: AtomicU64,
}

impl TickCounter {
    /// A counter at zero. Usable in a `static`.
    pub const fn new() -> Self {
        Self {
            ticks: AtomicU64::new(0),
        }
    }

    /// Record one tick and return the new count.
    pub fn tick(&self) -> u64 {
        self.ticks.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Current count.
    pub fn ticks(&self) -> u64 {
        self.ticks.load(Ordering::Relaxed)
    }

    /// Return the counter to zero.
    pub fn reset(&self) {
        self.ticks.store(0, Ordering::Relaxed);
    }

    /// Whole milliseconds elapsed at `frequency_hz`, or `None` for a zero
    /// frequency or an overflowing multiply.
    pub fn elapsed_ms(&self, frequency_hz: u32) -> Option<u64> {
        if frequency_hz == 0 {
            return None;
        }
        self.ticks()
            .checked_mul(1000)?
            .checked_div(frequency_hz as u64)
    }

    /// Whole seconds elapsed at `frequency_hz`, saturating instead of
    /// overflowing.
    pub fn elapsed_secs(&self, frequency_hz: u32) -> u64 {
        if frequency_hz == 0 {
            return 0;
        }
        self.ticks() / frequency_hz as u64
    }
}

impl Default for TickCounter {
    fn default() -> Self {
        Self::new()
    }
}

/// The kernel's timer ticks, advanced by [`on_timer_interrupt`].
pub static TIMER_TICKS: TickCounter = TickCounter::new();

/// Timer interrupt body: count one tick.
pub fn on_timer_interrupt() {
    TIMER_TICKS.tick();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divisors_cover_the_default_and_the_extremes() {
        // 100 Hz is the usual 10 ms tick.
        assert_eq!(pit_divisor(100), Some(11931));
        assert_eq!(pit_divisor(0), None);
        // Requests above the input clock clamp to a divisor of one.
        assert_eq!(pit_divisor(PIT_BASE_FREQUENCY * 2), Some(1));
        // Requests far below 18.2 Hz clamp to 65536, encoded as zero.
        assert_eq!(pit_divisor(1), Some(0));
    }

    #[test]
    fn effective_frequency_inverts_the_divisor() {
        assert_eq!(pit_frequency(11931), 100);
        assert_eq!(pit_frequency(0), PIT_BASE_FREQUENCY / 65536);
        assert_eq!(pit_frequency(1), PIT_BASE_FREQUENCY);
    }

    #[test]
    fn the_counter_advances_one_at_a_time() {
        let counter = TickCounter::new();
        assert_eq!(counter.ticks(), 0);
        assert_eq!(counter.tick(), 1);
        assert_eq!(counter.tick(), 2);
        assert_eq!(counter.ticks(), 2);
        counter.reset();
        assert_eq!(counter.ticks(), 0);
    }

    #[test]
    fn elapsed_time_is_derived_from_the_tick_rate() {
        let counter = TickCounter::new();
        for _ in 0..250 {
            counter.tick();
        }
        assert_eq!(counter.elapsed_ms(100), Some(2500));
        assert_eq!(counter.elapsed_secs(100), 2);
        assert_eq!(counter.elapsed_ms(0), None);
        assert_eq!(counter.elapsed_secs(0), 0);
        // 1000 ticks at 200 Hz is five seconds.
        for _ in 0..750 {
            counter.tick();
        }
        assert_eq!(counter.elapsed_ms(200), Some(5000));
    }

    #[test]
    fn an_overflowing_millisecond_multiply_is_reported() {
        let counter = TickCounter::new();
        counter.ticks.store(u64::MAX, Ordering::Relaxed);
        assert_eq!(counter.elapsed_ms(1000), None);
        // Seconds divide first, so they saturate gracefully instead.
        assert_eq!(counter.elapsed_secs(1000), u64::MAX / 1000);
    }
}

