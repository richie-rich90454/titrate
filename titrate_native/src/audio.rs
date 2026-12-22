//! Pure-Rust PCM sample generation and mixing for the audio host primitives.
//!
//! This module is a C-ABI dispatcher over the single PCM implementation in
//! `trc::bytecode::vm::natives::graphics_audio`. The bytecode VM and the
//! native host generate identical samples from identical arguments; only the
//! argument/result representations differ here.
//!
//! On Windows the host can also play a rendered buffer through `waveOut`
//! (winmm). The device stays optional at runtime: without one the documented
//! `audio output unavailable` error is returned and callers fall back to the
//! WAV writer.
//!
//! Headless audio *is* fully supported: wave generation, mixing and the
//! software mixer in `tt::audio` run everywhere, and `tt::audio` encodes the
//! result to a PCM WAV file through `File_writeBytes`.

use trc::bytecode::value::Value;
use trc::bytecode::vm::natives::lookup_builtin_native;

/// Largest sample buffer a single primitive call may produce (16M frames).
pub const MAX_FRAMES: usize = 1 << 24;

/// Error text surfaced by the audio output wrapper when no device exists.
pub const AUDIO_OUTPUT_UNAVAILABLE: &str = "audio output unavailable";

/// Status codes returned by the raw C-ABI primitives.
pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARG: i32 = -1;
pub const STATUS_UNAVAILABLE: i32 = -2;
pub const STATUS_ALLOC_FAILED: i32 = -3;

fn call(name: &str, args: &[Value]) -> Value {
    match lookup_builtin_native(name) {
        Some(native) => native(args).unwrap_or(Value::Int(STATUS_INVALID_ARG)),
        None => Value::Int(STATUS_INVALID_ARG),
    }
}

fn samples(name: &str, args: &[Value]) -> Vec<f64> {
    match call(name, args) {
        Value::Array { elements } => elements
            .iter()
            .map(|value| match value {
                Value::Double(v) => *v,
                Value::Float(v) => *v as f64,
                Value::Int(v) => *v as f64,
                Value::Long(v) => *v as f64,
                _ => 0.0,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn dispatch_frames(frames: i64) -> Option<i64> {
    if frames < 0 {
        None
    } else {
        Some(frames.min(MAX_FRAMES as i64))
    }
}

/// Generate samples following a sine wave at `freq` Hz.
pub fn sine(freq: f64, rate: f64, frames: i64, amp: f64) -> Vec<f64> {
    let Some(frames) = dispatch_frames(frames) else {
        return Vec::new();
    };
    samples(
        "Synth_sine",
        &[
            Value::Double(freq),
            Value::Double(rate),
            Value::Long(frames),
            Value::Double(amp),
        ],
    )
}

/// Generate samples following a square wave at `freq` Hz with duty `duty`.
pub fn square(freq: f64, rate: f64, frames: i64, amp: f64, duty: f64) -> Vec<f64> {
    let Some(frames) = dispatch_frames(frames) else {
        return Vec::new();
    };
    samples(
        "Synth_square",
        &[
            Value::Double(freq),
            Value::Double(rate),
            Value::Long(frames),
            Value::Double(amp),
            Value::Double(duty),
        ],
    )
}

/// Generate samples following a rising sawtooth at `freq` Hz.
pub fn saw(freq: f64, rate: f64, frames: i64, amp: f64) -> Vec<f64> {
    let Some(frames) = dispatch_frames(frames) else {
        return Vec::new();
    };
    samples(
        "Synth_saw",
        &[
            Value::Double(freq),
            Value::Double(rate),
            Value::Long(frames),
            Value::Double(amp),
        ],
    )
}

/// Generate deterministic white noise using xorshift64* (std only).
pub fn noise(seed: i64, frames: i64, amp: f64) -> Vec<f64> {
    let Some(frames) = dispatch_frames(frames) else {
        return Vec::new();
    };
    samples(
        "Synth_noise",
        &[Value::Long(seed), Value::Long(frames), Value::Double(amp)],
    )
}

/// Mix two sample buffers index by index, clamping the result to PCM range.
/// A missing sample in the shorter buffer is treated as silence.
pub fn mix(a: &[f64], b: &[f64]) -> Vec<f64> {
    let array = |values: &[f64]| Value::Array {
        elements: values.iter().map(|v| Value::Double(*v)).collect(),
    };
    samples("Synth_mix", &[array(a), array(b)])
}

/// Whether the host has a real audio output device.
///
/// This is separate from [`output_available`]: the latter reports what the
/// `AudioDevice` native can deliver, and the native bridge only forwards
/// device state today. Playback itself goes through [`play_samples`].
pub fn device_available() -> bool {
    #[cfg(windows)]
    {
        win_audio::device_count() > 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Play mono `samples` in [-1, 1] on the host audio device at `sample_rate`.
///
/// Each sample is duplicated across `channels` output channels. Returns
/// `AUDIO_OUTPUT_UNAVAILABLE` when no device exists, and waits (bounded) for
/// the buffer to drain so short clips finish deterministically.
pub fn play_samples(samples: &[f64], sample_rate: u32, channels: u16) -> Result<(), String> {
    #[cfg(windows)]
    {
        win_audio::play(samples, sample_rate, channels)
    }
    #[cfg(not(windows))]
    {
        let _ = (samples, sample_rate, channels);
        Err(AUDIO_OUTPUT_UNAVAILABLE.to_string())
    }
}

/// The bytecode VM reports the device through the shared native; this host
/// mirrors it instead of guessing.
pub fn output_available() -> bool {
    matches!(call("AudioDevice_isAvailable", &[]), Value::Bool(true))
}

pub fn output_status() -> i32 {
    match call("AudioDevice_status", &[]) {
        Value::Int(status) => status,
        _ => STATUS_UNAVAILABLE,
    }
}

pub fn output_reason() -> &'static str {
    AUDIO_OUTPUT_UNAVAILABLE
}

#[cfg(windows)]
mod win_audio {
    //! Minimal winmm `waveOut` bindings. The system import library ships with
    //! the MSVC toolchain, so no crate dependency is added.

    use super::AUDIO_OUTPUT_UNAVAILABLE;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::null_mut;
    use std::time::{Duration, Instant};

    const WAVE_MAPPER: u32 = u32::MAX;
    const WAVE_FORMAT_PCM: u16 = 1;
    const CALLBACK_NULL: u32 = 0;
    const MMSYSERR_NOERROR: u32 = 0;
    const WAVEHDR_DONE: u32 = 0x0000_0001;

    #[repr(C)]
    struct WaveFormatEx {
        format_tag: u16,
        channels: u16,
        samples_per_sec: u32,
        avg_bytes_per_sec: u32,
        block_align: u16,
        bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        data: *mut c_void,
        buffer_length: u32,
        bytes_recorded: u32,
        user: usize,
        flags: u32,
        loops: u32,
        next: *mut WaveHdr,
        reserved: usize,
    }

    #[link(name = "winmm")]
    extern "system" {
        fn waveOutGetNumDevs() -> u32;
        fn waveOutOpen(
            device: *mut *mut c_void,
            device_id: u32,
            format: *const WaveFormatEx,
            callback: usize,
            instance: usize,
            flags: u32,
        ) -> u32;
        fn waveOutPrepareHeader(device: *mut c_void, header: *mut WaveHdr, size: u32) -> u32;
        fn waveOutWrite(device: *mut c_void, header: *mut WaveHdr, size: u32) -> u32;
        fn waveOutUnprepareHeader(device: *mut c_void, header: *mut WaveHdr, size: u32) -> u32;
        fn waveOutClose(device: *mut c_void) -> u32;
    }

    pub(super) fn device_count() -> u32 {
        unsafe { waveOutGetNumDevs() }
    }

    pub(super) fn play(samples: &[f64], sample_rate: u32, channels: u16) -> Result<(), String> {
        let unavailable = || AUDIO_OUTPUT_UNAVAILABLE.to_string();
        if device_count() == 0 {
            return Err(unavailable());
        }
        if samples.is_empty() {
            return Ok(());
        }
        let rate = if sample_rate == 0 { 44100 } else { sample_rate };
        let channels = channels.max(1);
        let mut pcm: Vec<i16> = Vec::with_capacity(samples.len() * channels as usize);
        for sample in samples {
            let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f64) as i16;
            for _ in 0..channels {
                pcm.push(value);
            }
        }
        let format = WaveFormatEx {
            format_tag: WAVE_FORMAT_PCM,
            channels,
            samples_per_sec: rate,
            avg_bytes_per_sec: rate * channels as u32 * 2,
            block_align: channels * 2,
            bits_per_sample: 16,
            cb_size: 0,
        };
        let mut device: *mut c_void = null_mut();
        let opened =
            unsafe { waveOutOpen(&mut device, WAVE_MAPPER, &format, 0, 0, CALLBACK_NULL) };
        if opened != MMSYSERR_NOERROR {
            return Err(unavailable());
        }

        let bytes = (pcm.len() * size_of::<i16>()) as u32;
        let mut header: WaveHdr = unsafe { std::mem::zeroed() };
        header.data = pcm.as_ptr() as *mut c_void;
        header.buffer_length = bytes;
        let header_size = size_of::<WaveHdr>() as u32;

        let result = unsafe {
            if waveOutPrepareHeader(device, &mut header, header_size) != MMSYSERR_NOERROR
                || waveOutWrite(device, &mut header, header_size) != MMSYSERR_NOERROR
            {
                Err(unavailable())
            } else {
                // Bound the wait by the clip length plus one second of slack.
                let clip = Duration::from_millis(
                    bytes as u64 * 1000 / (rate as u64 * channels as u64 * 2),
                );
                let deadline = Instant::now() + clip + Duration::from_secs(1);
                while header.flags & WAVEHDR_DONE == 0 && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                }
                waveOutUnprepareHeader(device, &mut header, header_size);
                Ok(())
            }
        };
        unsafe { waveOutClose(device) };
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm(name: &str, args: &[Value]) -> Value {
        (lookup_builtin_native(name).unwrap())(args).unwrap()
    }

    fn vm_samples(value: &Value) -> Vec<f64> {
        match value {
            Value::Array { elements } => elements
                .iter()
                .map(|v| match v {
                    Value::Double(d) => *d,
                    _ => panic!("expected a double sample"),
                })
                .collect(),
            _ => panic!("expected an array result"),
        }
    }

    fn vm_int(value: &Value) -> i64 {
        match value {
            Value::Int(v) => *v as i64,
            Value::Long(v) => *v,
            _ => panic!("expected an integer result"),
        }
    }

    #[test]
    fn wave_generation_matches_vm_samples() {
        let sine_args = [
            Value::Double(1000.0),
            Value::Double(4000.0),
            Value::Long(4),
            Value::Double(1.0),
        ];
        let s = sine(1000.0, 4000.0, 4, 1.0);
        assert_eq!(s, vm_samples(&vm("Synth_sine", &sine_args)));
        assert!(s[0].abs() < 1e-12);
        assert!((s[1] - 1.0).abs() < 1e-12);

        let square_args = [
            Value::Double(1000.0),
            Value::Double(4000.0),
            Value::Long(4),
            Value::Double(1.0),
            Value::Double(0.5),
        ];
        let sq = square(1000.0, 4000.0, 4, 1.0, 0.5);
        assert_eq!(sq, vm_samples(&vm("Synth_square", &square_args)));
        assert_eq!(sq, vec![1.0, 1.0, -1.0, -1.0]);

        let saw_args = [
            Value::Double(1000.0),
            Value::Double(4000.0),
            Value::Long(4),
            Value::Double(1.0),
        ];
        let sw = saw(1000.0, 4000.0, 4, 1.0);
        assert_eq!(sw, vm_samples(&vm("Synth_saw", &saw_args)));
        assert_eq!(sw.len(), 4);
        assert!((sw[0] + 1.0).abs() < 1e-12);
        assert!((sw[1] + 0.5).abs() < 1e-12);
        assert!(sw[2].abs() < 1e-12);
        assert!((sw[3] - 0.5).abs() < 1e-12);

        let n = noise(42, 8, 0.9);
        assert_eq!(
            n,
            vm_samples(&vm(
                "Synth_noise",
                &[Value::Long(42), Value::Long(8), Value::Double(0.9)]
            ))
        );
        assert_eq!(n, noise(42, 8, 0.9));
        assert_ne!(n, noise(43, 8, 0.9));
        assert!(n.iter().all(|v| v.abs() <= 0.9));
    }

    #[test]
    fn mix_matches_vm_and_clamps_to_pcm_range() {
        let a = vec![0.25, 0.75];
        let b = vec![0.25, 0.75, -0.5];
        let array = |values: &[f64]| Value::Array {
            elements: values.iter().map(|v| Value::Double(*v)).collect(),
        };
        let mixed = mix(&a, &b);
        assert_eq!(mixed, vm_samples(&vm("Synth_mix", &[array(&a), array(&b)])));
        assert_eq!(mixed, vec![0.5, 1.0, -0.5]);
    }

    #[test]
    fn device_state_matches_vm() {
        // Query the host; this machine may or may not have a device.
        let available = output_available();
        // The host wrapper and the raw device probe share one source.
        assert_eq!(device_available(), available);

        // The VM must agree with the host on availability.
        assert_eq!(
            matches!(vm("AudioDevice_isAvailable", &[]), Value::Bool(true)),
            available,
            "the VM must mirror the host's audio availability"
        );

        // Status mirrors availability: >= 0 with a device, -1 without.
        let status = vm_int(&vm("AudioDevice_status", &[]));
        assert_eq!(output_status() as i64, status);

        // The documented reason is stable.
        assert_eq!(output_reason(), AUDIO_OUTPUT_UNAVAILABLE);

        // An empty buffer never starts playback, so the result is a typed
        // message; only its shape depends on the device state.
        let play_message = match vm("AudioDevice_play", &[]) {
            Value::String(message) => message.as_str().to_string(),
            _ => panic!("expected a string result"),
        };
        if available {
            assert!(status >= 0);
            assert!(!play_message.is_empty(), "the VM must return a message");
        } else {
            assert_eq!(status, -1);
            assert_eq!(play_message, output_reason());
        }
    }

    #[test]
    fn playback_smoke_test_is_bounded() {
        let tone: Vec<f64> = (0..441)
            .map(|i| 0.05 * (i as f64 * std::f64::consts::TAU * 440.0 / 44100.0).sin())
            .collect();
        let start = std::time::Instant::now();
        let result = play_samples(&tone, 44100, 1);
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "playback must not hang"
        );
        match result {
            Ok(()) => assert!(device_available()),
            Err(message) => assert_eq!(message, AUDIO_OUTPUT_UNAVAILABLE),
        }
        // An empty buffer is a successful no-op on a device and never plays.
        if device_available() {
            assert_eq!(play_samples(&[], 44100, 1), Ok(()));
        }
    }

    #[test]
    fn invalid_frame_count_matches_vm_error() {
        assert!(sine(1000.0, 4000.0, 0, 1.0).is_empty());
        assert!(noise(42, 0, 0.9).is_empty());
        let err = (lookup_builtin_native("Synth_sine").unwrap())(
            &[
                Value::Double(1000.0),
                Value::Double(4000.0),
                Value::Long(0),
                Value::Double(1.0),
            ],
        )
        .unwrap_err();
        assert_eq!(err, "Synth: invalid wave parameters");
        let err = (lookup_builtin_native("Synth_noise").unwrap())(
            &[Value::Long(42), Value::Long(0), Value::Double(0.9)],
        )
        .unwrap_err();
        assert_eq!(err, "Synth: invalid frame count");
    }
}
