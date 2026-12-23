// VM-side graphics and audio natives.
//
// This module owns the single store behind both dispatch layers: the bytecode
// natives here and the C-ABI host primitives in titrate_native, which call
// these natives through `lookup_builtin_native`. Each layer only converts
// arguments and results to its own representation.

use super::super::super::value::Value;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

const MAX_PIXELS: usize = 1 << 24;
const MAX_FRAMES: i64 = 1 << 24;

const STATUS_OK: i64 = 0;
const STATUS_BACKEND_UNAVAILABLE: i64 = -1;
const STATUS_INVALID_ARGUMENT: i64 = -2;

const WINDOW_BACKEND_UNAVAILABLE: &str = "windowing backend unavailable";
const INVALID_WINDOW_SIZE: &str = "invalid window size";
const AUDIO_OUTPUT_UNAVAILABLE: &str = "audio output unavailable";

/// Input code delivered when the host window was closed by the user.
#[cfg_attr(not(windows), allow(dead_code))]
const WINDOW_CLOSED: i64 = -1;

/// Base of the reserved present code `PRESENT_BASE - canvas_handle`. While a
/// window is open these codes paint that canvas instead of entering the queue.
#[cfg_attr(not(windows), allow(dead_code))]
const PRESENT_BASE: i64 = -2;

struct PixelBuffer {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
}

thread_local! {
    static BUFFERS: RefCell<HashMap<i64, PixelBuffer>> = RefCell::new(HashMap::new());
    static NEXT_HANDLE: Cell<i64> = const { Cell::new(1) };
    static INPUT_QUEUE: RefCell<VecDeque<i64>> = const { RefCell::new(VecDeque::new()) };
}

fn window_create(width: i64, height: i64) -> i64 {
    #[cfg(windows)]
    {
        if width <= 0 || height <= 0 {
            return if win32::close() {
                STATUS_OK
            } else {
                STATUS_INVALID_ARGUMENT
            };
        }
        if width > i32::MAX as i64 || height > i32::MAX as i64 {
            return STATUS_INVALID_ARGUMENT;
        }
        if win32::create(width as i32, height as i32) {
            STATUS_OK
        } else {
            STATUS_BACKEND_UNAVAILABLE
        }
    }
    #[cfg(not(windows))]
    {
        if width <= 0 || height <= 0 {
            STATUS_INVALID_ARGUMENT
        } else {
            STATUS_BACKEND_UNAVAILABLE
        }
    }
}

fn window_backend_available() -> bool {
    cfg!(windows)
}

fn input_push(code: i64) {
    #[cfg(windows)]
    if code <= PRESENT_BASE && win32::is_open() {
        let handle = PRESENT_BASE - code;
        if win32::present(handle) == STATUS_OK {
            return;
        }
    }
    INPUT_QUEUE.with(|queue| queue.borrow_mut().push_back(code));
}

fn input_poll() -> i64 {
    #[cfg(windows)]
    win32::pump();
    INPUT_QUEUE.with(|queue| queue.borrow_mut().pop_front().unwrap_or(0))
}

fn with_buffer<F, R>(handle: i64, f: F) -> Option<R>
where
    F: FnOnce(&PixelBuffer) -> R,
{
    BUFFERS.with(|buffers| {
        let buffers = buffers.borrow();
        buffers.get(&handle).map(f)
    })
}

fn with_buffer_mut<F, R>(handle: i64, f: F) -> Option<R>
where
    F: FnOnce(&mut PixelBuffer) -> R,
{
    BUFFERS.with(|buffers| {
        let mut buffers = buffers.borrow_mut();
        buffers.get_mut(&handle).map(f)
    })
}

fn buffer_create(width: i64, height: i64) -> i64 {
    if width <= 0 || height <= 0 {
        return STATUS_INVALID_ARGUMENT;
    }
    let (width, height) = (width as usize, height as usize);
    let Some(count) = width.checked_mul(height) else {
        return STATUS_INVALID_ARGUMENT;
    };
    if count > MAX_PIXELS {
        return STATUS_INVALID_ARGUMENT;
    }
    let handle = NEXT_HANDLE.with(|next| {
        let id = next.get();
        next.set(id.saturating_add(1));
        id
    });
    BUFFERS.with(|buffers| {
        buffers.borrow_mut().insert(
            handle,
            PixelBuffer {
                width,
                height,
                pixels: vec![0; count],
            },
        );
    });
    handle
}

fn buffer_destroy(handle: i64) -> i64 {
    BUFFERS.with(|buffers| {
        if buffers.borrow_mut().remove(&handle).is_some() {
            STATUS_OK
        } else {
            STATUS_INVALID_ARGUMENT
        }
    })
}

fn buffer_set(handle: i64, x: i64, y: i64, rgba: i64) -> i64 {
    if x < 0 || y < 0 {
        return STATUS_INVALID_ARGUMENT;
    }
    let written = with_buffer_mut(handle, |buffer| {
        let (x, y) = (x as usize, y as usize);
        if x >= buffer.width || y >= buffer.height {
            return false;
        }
        buffer.pixels[y * buffer.width + x] = rgba as u32;
        true
    });
    match written {
        Some(true) => STATUS_OK,
        _ => STATUS_INVALID_ARGUMENT,
    }
}

fn buffer_get(handle: i64, x: i64, y: i64) -> i64 {
    if x < 0 || y < 0 {
        return STATUS_INVALID_ARGUMENT;
    }
    let pixel = with_buffer(handle, |buffer| {
        let (x, y) = (x as usize, y as usize);
        if x >= buffer.width || y >= buffer.height {
            return None;
        }
        Some(buffer.pixels[y * buffer.width + x] as i64)
    });
    pixel.flatten().unwrap_or(STATUS_INVALID_ARGUMENT)
}

fn buffer_clear(handle: i64, rgba: i64) -> i64 {
    let cleared = with_buffer_mut(handle, |buffer| {
        buffer.pixels.fill(rgba as u32);
    });
    match cleared {
        Some(()) => STATUS_OK,
        None => STATUS_INVALID_ARGUMENT,
    }
}

fn buffer_width(handle: i64) -> i64 {
    with_buffer(handle, |buffer| buffer.width as i64).unwrap_or(STATUS_INVALID_ARGUMENT)
}

fn buffer_height(handle: i64) -> i64 {
    with_buffer(handle, |buffer| buffer.height as i64).unwrap_or(STATUS_INVALID_ARGUMENT)
}

fn frame_count(frames: i64) -> usize {
    if frames <= 0 {
        return 0;
    }
    (frames as usize).min(MAX_FRAMES as usize)
}

fn amplitude(amp: f64) -> f64 {
    if !amp.is_finite() {
        return 0.0;
    }
    amp.abs().min(1.0)
}

fn frequency(freq: f64) -> f64 {
    if freq.is_finite() && freq > 0.0 {
        freq
    } else {
        0.0
    }
}

fn sample_rate(rate: f64) -> f64 {
    if rate.is_finite() && rate > 0.0 {
        rate
    } else {
        44100.0
    }
}

fn sine(freq: f64, rate: f64, frames: i64, amp: f64) -> Vec<f64> {
    let n = frame_count(frames);
    let amp = amplitude(amp);
    let step = std::f64::consts::TAU * frequency(freq) / sample_rate(rate);
    let mut phase: f64 = 0.0;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(amp * phase.sin());
        phase = (phase + step) % std::f64::consts::TAU;
    }
    out
}

fn square(freq: f64, rate: f64, frames: i64, amp: f64, duty: f64) -> Vec<f64> {
    let n = frame_count(frames);
    let amp = amplitude(amp);
    let mut duty = if duty.is_finite() { duty } else { 0.5 };
    if duty <= 0.0 || duty >= 1.0 {
        duty = 0.5;
    }
    let step = frequency(freq) / sample_rate(rate);
    let mut phase = 0.0;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(if phase < duty { amp } else { -amp });
        phase = (phase + step) % 1.0;
    }
    out
}

fn saw(freq: f64, rate: f64, frames: i64, amp: f64) -> Vec<f64> {
    let n = frame_count(frames);
    let amp = amplitude(amp);
    let step = frequency(freq) / sample_rate(rate);
    let mut phase = 0.0;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(amp * (2.0 * phase - 1.0));
        phase = (phase + step) % 1.0;
    }
    out
}

fn noise(seed: i64, frames: i64, amp: f64) -> Vec<f64> {
    let n = frame_count(frames);
    let amp = amplitude(amp);
    let mut state = ((seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let value = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
        out.push((value as f64 / u64::MAX as f64) * 2.0 * amp - amp);
    }
    out
}

fn mix(a: &[f64], b: &[f64]) -> Vec<f64> {
    let n = a.len().max(b.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0.0);
        let y = b.get(i).copied().unwrap_or(0.0);
        out.push((x + y).clamp(-1.0, 1.0));
    }
    out
}

fn int_arg(args: &[Value], index: usize) -> i64 {
    match args.get(index) {
        Some(Value::Int(v)) => *v as i64,
        Some(Value::Long(v)) => *v,
        _ => 0,
    }
}

fn f64_arg(args: &[Value], index: usize) -> f64 {
    match args.get(index) {
        Some(Value::Double(v)) => *v,
        Some(Value::Float(v)) => *v as f64,
        Some(Value::Int(v)) => *v as f64,
        Some(Value::Long(v)) => *v as f64,
        _ => 0.0,
    }
}

pub(crate) fn native_graphics_window_create(args: &[Value]) -> Result<Value, String> {
    let message = match window_create(int_arg(args, 0), int_arg(args, 1)) {
        STATUS_BACKEND_UNAVAILABLE => WINDOW_BACKEND_UNAVAILABLE,
        STATUS_INVALID_ARGUMENT => INVALID_WINDOW_SIZE,
        _ => "",
    };
    Ok(Value::String(Rc::new(message.to_string())))
}

pub(crate) fn native_graphics_window_is_available(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(window_backend_available()))
}

pub(crate) fn native_graphics_input_push(args: &[Value]) -> Result<Value, String> {
    input_push(int_arg(args, 0));
    Ok(Value::Void)
}

pub(crate) fn native_graphics_input_poll(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::Int(input_poll() as i32))
}

pub(crate) fn native_graphics_buffer_create(args: &[Value]) -> Result<Value, String> {
    let handle = buffer_create(int_arg(args, 0), int_arg(args, 1));
    Ok(if handle > 0 {
        Value::Long(handle)
    } else {
        Value::Int(handle as i32)
    })
}

pub(crate) fn native_graphics_buffer_destroy(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(buffer_destroy(int_arg(args, 0)) == STATUS_OK))
}

pub(crate) fn native_graphics_buffer_set(args: &[Value]) -> Result<Value, String> {
    let ok = buffer_set(
        int_arg(args, 0),
        int_arg(args, 1),
        int_arg(args, 2),
        int_arg(args, 3),
    ) == STATUS_OK;
    Ok(Value::Bool(ok))
}

pub(crate) fn native_graphics_buffer_get(args: &[Value]) -> Result<Value, String> {
    let pixel = buffer_get(int_arg(args, 0), int_arg(args, 1), int_arg(args, 2));
    Ok(if pixel < 0 {
        Value::Int(-1)
    } else {
        // .tr stores colors as i32; keep the sign-extended shape.
        Value::Long(pixel as i32 as i64)
    })
}

pub(crate) fn native_graphics_buffer_clear(args: &[Value]) -> Result<Value, String> {
    let ok = buffer_clear(int_arg(args, 0), int_arg(args, 1)) == STATUS_OK;
    Ok(Value::Bool(ok))
}

pub(crate) fn native_graphics_buffer_width(args: &[Value]) -> Result<Value, String> {
    let width = buffer_width(int_arg(args, 0));
    Ok(Value::Long(if width < 0 { -1 } else { width }))
}

pub(crate) fn native_graphics_buffer_height(args: &[Value]) -> Result<Value, String> {
    let height = buffer_height(int_arg(args, 0));
    Ok(Value::Int(if height < 0 { -1 } else { height as i32 }))
}

fn wave(args: &[Value], kind: &str) -> Result<Value, String> {
    let freq = f64_arg(args, 0);
    let rate = f64_arg(args, 1);
    let frames = int_arg(args, 2);
    let amp = f64_arg(args, 3);
    let duty = if kind == "square" { f64_arg(args, 4) } else { 0.5 };
    if rate <= 0.0 || frames <= 0 || frames > MAX_FRAMES {
        return Err("Synth: invalid wave parameters".to_string());
    }
    let samples = match kind {
        "sine" => sine(freq, rate, frames, amp),
        "square" => square(freq, rate, frames, amp, duty),
        "saw" => saw(freq, rate, frames, amp),
        _ => vec![0.0; frame_count(frames)],
    };
    Ok(Value::Array {
        elements: samples.into_iter().map(Value::Double).collect(),
    })
}

pub(crate) fn native_synth_sine(args: &[Value]) -> Result<Value, String> {
    wave(args, "sine")
}

pub(crate) fn native_synth_square(args: &[Value]) -> Result<Value, String> {
    wave(args, "square")
}

pub(crate) fn native_synth_saw(args: &[Value]) -> Result<Value, String> {
    wave(args, "saw")
}

pub(crate) fn native_synth_noise(args: &[Value]) -> Result<Value, String> {
    let seed = int_arg(args, 0);
    let frames = int_arg(args, 1);
    let amp = f64_arg(args, 2);
    if frames <= 0 || frames > MAX_FRAMES {
        return Err("Synth: invalid frame count".to_string());
    }
    Ok(Value::Array {
        elements: noise(seed, frames, amp)
            .into_iter()
            .map(Value::Double)
            .collect(),
    })
}

fn doubles_from(args: &[Value], index: usize) -> Vec<f64> {
    match args.get(index) {
        Some(Value::Array { elements }) => elements.iter().map(|v| v.to_f64().unwrap_or(0.0)).collect(),
        Some(Value::ClassInstance { fields, .. }) => {
            let borrowed = fields.borrow();
            match borrowed.get("_elements") {
                Some(Value::Array { elements }) => {
                    elements.iter().map(|v| v.to_f64().unwrap_or(0.0)).collect()
                }
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

pub(crate) fn native_synth_mix(args: &[Value]) -> Result<Value, String> {
    let a = doubles_from(args, 0);
    let b = doubles_from(args, 1);
    let cap = MAX_FRAMES as usize;
    let samples = mix(&a[..a.len().min(cap)], &b[..b.len().min(cap)]);
    Ok(Value::Array {
        elements: samples.into_iter().map(Value::Double).collect(),
    })
}

pub(crate) fn native_audio_device_is_available(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(audio_output_available()))
}

pub(crate) fn native_audio_device_status(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::Int(if audio_output_available() {
        STATUS_OK as i32
    } else {
        STATUS_BACKEND_UNAVAILABLE as i32
    }))
}

pub(crate) fn native_audio_device_play(args: &[Value]) -> Result<Value, String> {
    let samples = doubles_from(args, 0);
    let message: String = if samples.is_empty() {
        // An empty buffer never starts playback.
        AUDIO_OUTPUT_UNAVAILABLE.to_string()
    } else {
        match play_samples(&samples) {
            Ok(()) => String::new(),
            Err(message) => message,
        }
    };
    Ok(Value::String(Rc::new(message)))
}

fn audio_output_available() -> bool {
    #[cfg(windows)]
    {
        win_audio::device_count() > 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Play mono samples in [-1, 1] at 44.1 kHz.
///
/// shortcut: the native ABI carries only the sample buffer, so the device
/// always gets 44.1 kHz mono; upgrade by passing rate/channels through the
/// AudioDevice native signature.
fn play_samples(samples: &[f64]) -> Result<(), String> {
    #[cfg(windows)]
    {
        win_audio::play(samples, 44100, 1)
    }
    #[cfg(not(windows))]
    {
        let _ = samples;
        Err(AUDIO_OUTPUT_UNAVAILABLE.to_string())
    }
}

#[cfg(windows)]
mod win32 {
    //! Minimal user32/gdi32 bindings for the VM's own window. The native host
    //! in titrate_native has a parallel implementation because it depends on
    //! trc, not the other way around, so this FFI cannot be shared.

    use super::{
        with_buffer, STATUS_BACKEND_UNAVAILABLE, STATUS_INVALID_ARGUMENT, STATUS_OK,
        WINDOW_CLOSED,
    };
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};

    type Hwnd = *mut c_void;
    type Hdc = *mut c_void;
    type Hinstance = *mut c_void;
    type Hicon = *mut c_void;
    type Hcursor = *mut c_void;
    type Hbrush = *mut c_void;
    type WndProc = Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>;

    const CS_HREDRAW: u32 = 0x0002;
    const CS_VREDRAW: u32 = 0x0001;
    const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
    const CW_USEDEFAULT: i32 = 0x8000_0000u32 as i32;
    const SW_SHOW: i32 = 5;
    const WM_DESTROY: u32 = 0x0002;
    const WM_PAINT: u32 = 0x000F;
    const WM_CLOSE: u32 = 0x0010;
    const WM_QUIT: u32 = 0x0012;
    const PM_REMOVE: u32 = 0x0001;
    const COLOR_WINDOW: usize = 5;
    const IDC_ARROW: usize = 32512;
    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;
    const SRCCOPY: u32 = 0x00CC_0020;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        point: Point,
    }

    #[repr(C)]
    struct PaintStruct {
        hdc: Hdc,
        erase: i32,
        paint: Rect,
        restore: i32,
        inc_update: i32,
        reserved: [u8; 32],
    }

    #[repr(C)]
    struct WndClassW {
        style: u32,
        wnd_proc: WndProc,
        cls_extra: i32,
        wnd_extra: i32,
        instance: Hinstance,
        icon: Hicon,
        cursor: Hcursor,
        background: Hbrush,
        menu_name: *const u16,
        class_name: *const u16,
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_pels_per_meter: i32,
        y_pels_per_meter: i32,
        clr_used: u32,
        clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        header: BitmapInfoHeader,
        colors: [u32; 1],
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(class: *const WndClassW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: Hwnd,
            menu: *mut c_void,
            instance: Hinstance,
            param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, message: u32, w_param: usize, l_param: isize) -> isize;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, command: i32) -> i32;
        fn UpdateWindow(hwnd: Hwnd) -> i32;
        fn PeekMessageW(
            message: *mut Msg,
            hwnd: Hwnd,
            filter_min: u32,
            filter_max: u32,
            remove: u32,
        ) -> i32;
        fn TranslateMessage(message: *const Msg) -> i32;
        fn DispatchMessageW(message: *const Msg) -> isize;
        fn PostQuitMessage(exit_code: i32);
        #[cfg(test)]
        fn PostMessageW(hwnd: Hwnd, message: u32, w_param: usize, l_param: isize) -> i32;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn InvalidateRect(hwnd: Hwnd, rect: *const Rect, erase: i32) -> i32;
        fn BeginPaint(hwnd: Hwnd, paint: *mut PaintStruct) -> Hdc;
        fn EndPaint(hwnd: Hwnd, paint: *const PaintStruct) -> i32;
        fn LoadCursorW(instance: Hinstance, name: *const u16) -> Hcursor;
        fn GetModuleHandleW(name: *const u16) -> Hinstance;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn StretchDIBits(
            hdc: Hdc,
            dest_x: i32,
            dest_y: i32,
            dest_width: i32,
            dest_height: i32,
            src_x: i32,
            src_y: i32,
            src_width: i32,
            src_height: i32,
            bits: *const c_void,
            info: *const BitmapInfo,
            usage: u32,
            rop: u32,
        ) -> i32;
    }

    struct WindowState {
        hwnd: Hwnd,
        width: i32,
        height: i32,
        /// GDI-ready 32-bit pixels (`0x00RRGGBB`) for the next paint.
        source: Vec<u32>,
    }

    thread_local! {
        static WINDOW: RefCell<Option<WindowState>> = const { RefCell::new(None) };
    }
    static CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn ensure_class() {
        if CLASS_REGISTERED.load(Ordering::Relaxed) {
            return;
        }
        let class_name = wide("TitrateVmWindow");
        let mut class: WndClassW = unsafe { std::mem::zeroed() };
        class.style = CS_HREDRAW | CS_VREDRAW;
        class.wnd_proc = Some(window_proc);
        class.instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        class.cursor = unsafe { LoadCursorW(null_mut(), IDC_ARROW as *const u16) };
        class.background = (COLOR_WINDOW + 1) as Hbrush;
        class.class_name = class_name.as_ptr();
        unsafe { RegisterClassW(&class) };
        CLASS_REGISTERED.store(true, Ordering::Relaxed);
    }

    pub(super) fn create(width: i32, height: i32) -> bool {
        ensure_class();
        close();
        let class_name = wide("TitrateVmWindow");
        let title = wide("Titrate");
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                width,
                height,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            )
        };
        if hwnd.is_null() {
            return false;
        }
        WINDOW.with(|window| {
            *window.borrow_mut() = Some(WindowState {
                hwnd,
                width,
                height,
                source: Vec::new(),
            })
        });
        // Hidden under `cargo test`; integration tests set the env var because
        // they run against a library build where `cfg!(test)` is false.
        let visible = !cfg!(test) && std::env::var_os("TITRATE_WINDOW_HIDDEN").is_none();
        if visible {
            unsafe {
                ShowWindow(hwnd, SW_SHOW);
                UpdateWindow(hwnd);
            }
        }
        true
    }

    pub(super) fn close() -> bool {
        let state = WINDOW.with(|window| window.borrow_mut().take());
        match state {
            Some(state) => unsafe { DestroyWindow(state.hwnd) != 0 },
            None => false,
        }
    }

    pub(super) fn is_open() -> bool {
        WINDOW.with(|window| window.borrow().is_some())
    }

    pub(super) fn pump() {
        unsafe {
            let mut message: Msg = std::mem::zeroed();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if message.message == WM_QUIT {
                    break;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    pub(super) fn present(handle: i64) -> i64 {
        let Some((width, height, pixels)) = read_buffer(handle) else {
            return STATUS_INVALID_ARGUMENT;
        };
        let hwnd = WINDOW.with(|window| {
            let mut window = window.borrow_mut();
            let state = window.as_mut()?;
            state.width = width;
            state.height = height;
            state.source = pixels;
            Some(state.hwnd)
        });
        let Some(hwnd) = hwnd else {
            return STATUS_BACKEND_UNAVAILABLE;
        };
        unsafe {
            InvalidateRect(hwnd, std::ptr::null(), 1);
            UpdateWindow(hwnd);
        }
        pump();
        STATUS_OK
    }

    /// Snapshot a pixel buffer from the shared store in one pass.
    fn read_buffer(handle: i64) -> Option<(i32, i32, Vec<u32>)> {
        with_buffer(handle, |buffer| {
            (
                buffer.width as i32,
                buffer.height as i32,
                buffer.pixels.iter().map(|p| rgba_to_bgr(*p)).collect(),
            )
        })
        .filter(|(width, height, _)| *width > 0 && *height > 0)
    }

    /// Titrate packs colors as `0xAABBGGRR`; GDI's 32-bit DIB expects the
    /// bytes B, G, R, A in memory, i.e. `0xAARRGGBB` as a little-endian u32.
    fn rgba_to_bgr(pixel: u32) -> u32 {
        ((pixel & 0xFF) << 16) | (pixel & 0xFF00) | ((pixel >> 16) & 0xFF)
    }

    fn paint(hdc: Hdc) {
        WINDOW.with(|window| {
            let window = window.borrow();
            let Some(state) = window.as_ref() else {
                return;
            };
            let mut rect: Rect = unsafe { std::mem::zeroed() };
            if unsafe { GetClientRect(state.hwnd, &mut rect) } == 0 {
                return;
            }
            let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
            if width <= 0 || height <= 0 || state.source.is_empty() {
                return;
            }
            let mut info: BitmapInfo = unsafe { std::mem::zeroed() };
            info.header.size = size_of::<BitmapInfoHeader>() as u32;
            info.header.width = state.width;
            // Negative height selects a top-down DIB, matching row order.
            info.header.height = -state.height;
            info.header.planes = 1;
            info.header.bit_count = 32;
            info.header.compression = BI_RGB;
            unsafe {
                StretchDIBits(
                    hdc,
                    0,
                    0,
                    width,
                    height,
                    0,
                    0,
                    state.width,
                    state.height,
                    state.source.as_ptr() as *const c_void,
                    &info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
            }
        });
    }

    unsafe extern "system" fn window_proc(
        hwnd: Hwnd,
        message: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match message {
            WM_PAINT => {
                let mut paint_struct: PaintStruct = unsafe { std::mem::zeroed() };
                let hdc = unsafe { BeginPaint(hwnd, &mut paint_struct) };
                if !hdc.is_null() {
                    paint(hdc);
                }
                unsafe { EndPaint(hwnd, &paint_struct) };
                0
            }
            WM_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                let tracked = WINDOW.with(|window| window.borrow_mut().take().is_some());
                if tracked {
                    super::INPUT_QUEUE
                        .with(|queue| queue.borrow_mut().push_back(WINDOW_CLOSED));
                }
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, message, w_param, l_param) },
        }
    }

    /// Test hook: ask the window to close through its message queue.
    #[cfg(test)]
    pub(super) fn post_close() -> bool {
        let hwnd = WINDOW.with(|window| window.borrow().as_ref().map(|state| state.hwnd));
        match hwnd {
            Some(hwnd) => unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0 },
            None => false,
        }
    }
}

#[cfg(windows)]
mod win_audio {
    //! Minimal winmm `waveOut` bindings. The native host in titrate_native has
    //! a parallel copy for the same reason as `win32` above.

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

    #[test]
    fn window_backend_matches_the_platform() {
        assert_eq!(window_backend_available(), cfg!(windows));
        assert_eq!(window_create(0, 240), STATUS_INVALID_ARGUMENT);
    }

    #[cfg(windows)]
    #[test]
    fn hidden_window_lifecycle_presents_a_canvas() {
        assert_eq!(window_create(48, 32), STATUS_OK);
        assert!(win32::is_open());

        // An unknown canvas is rejected; a real buffer paints and is consumed.
        assert_eq!(win32::present(i64::MAX), STATUS_INVALID_ARGUMENT);
        let canvas = buffer_create(4, 3);
        assert!(canvas > 0);
        assert_eq!(buffer_set(canvas, 1, 1, 0xFF0000FF), STATUS_OK);
        assert_eq!(win32::present(canvas), STATUS_OK);

        input_push(PRESENT_BASE - canvas);
        assert_eq!(input_poll(), 0);
        input_push(65);
        assert_eq!(input_poll(), 65);

        // A zero-size create is the documented release request.
        assert_eq!(window_create(0, 0), STATUS_OK);
        assert!(!win32::is_open());
        assert_eq!(window_create(0, 0), STATUS_INVALID_ARGUMENT);
        assert_eq!(buffer_destroy(canvas), STATUS_OK);
    }

    #[cfg(windows)]
    #[test]
    fn closing_the_window_delivers_the_closed_event_once() {
        assert_eq!(window_create(32, 24), STATUS_OK);
        assert!(win32::post_close());
        assert_eq!(input_poll(), WINDOW_CLOSED);
        assert_eq!(input_poll(), 0);
        assert!(!win32::is_open());
    }

    #[test]
    fn audio_device_play_is_bounded_and_typed() {
        let empty: Vec<Value> = Vec::new();
        match native_audio_device_play(&empty).unwrap() {
            Value::String(message) => assert_eq!(message.as_str(), AUDIO_OUTPUT_UNAVAILABLE),
            other => panic!("expected a string, got {:?}", other),
        }
        let tone = Value::Array {
            elements: (0..64)
                .map(|i| Value::Double(0.05 * (i as f64 * 0.1).sin()))
                .collect(),
        };
        let start = std::time::Instant::now();
        match native_audio_device_play(&[tone]).unwrap() {
            Value::String(message) => {
                assert!(message.is_empty() || message.as_str() == AUDIO_OUTPUT_UNAVAILABLE)
            }
            other => panic!("expected a string, got {:?}", other),
        }
        // With a real device the call may block while the driver opens and
        // drains the buffer, which is outside the VM's control; the native
        // itself bounds its wait (clip + 1s). Assert only that the result is
        // typed and the call completes, plus a generous upper bound.
        assert!(start.elapsed() < std::time::Duration::from_secs(60));
    }
}
