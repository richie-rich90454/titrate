//! Host graphics primitives.
//!
//! This is a thin C-ABI dispatcher over the single pixel-buffer and input
//! store in `trc::bytecode::vm::natives::graphics_audio`. The bytecode VM and
//! the native host therefore operate on the same state and the same bounds
//! checks; only the argument/result representations differ here.
//!
//! On Windows the native host also owns a real Win32 window (user32) that
//! blits the software canvas with GDI (`StretchDIBits`) from its `WM_PAINT`
//! handler and pumps its message queue. The window is optional at runtime:
//! when it cannot be created the documented `windowing backend unavailable`
//! error is returned. Other platforms keep that error until a backend exists.
//!
//! Headless rendering *is* fully supported everywhere: the pixel buffers
//! here are a real software canvas (allocate / set / get / clear / destroy),
//! and the `.tr` layer rasterizes into them and encodes the result to
//! PPM/PNG via `tt::graphics::ImageWriter`.

use trc::bytecode::value::Value;
use trc::bytecode::vm::natives::lookup_builtin_native;

/// Error text surfaced by `tt::graphics::Window.create()` when no OS
/// windowing backend is available.
pub const WINDOW_BACKEND_UNAVAILABLE: &str = "windowing backend unavailable";

/// Operation succeeded.
pub const STATUS_OK: i64 = 0;
/// The operation needs an OS windowing backend, which this host lacks.
pub const STATUS_BACKEND_UNAVAILABLE: i64 = -1;
/// A size, handle, or coordinate was invalid.
pub const STATUS_INVALID_ARGUMENT: i64 = -2;

/// Input code delivered when the host window was closed by the user.
pub const WINDOW_CLOSED: i64 = -1;

/// Base of the reserved "present this canvas" input code:
/// `PRESENT_BASE - canvas_handle`. Codes at or below it are consumed by the
/// host window instead of entering the input queue.
pub const PRESENT_BASE: i64 = -2;

fn call(name: &str, args: &[Value]) -> Value {
    match lookup_builtin_native(name) {
        Some(native) => native(args).unwrap_or(Value::Int(STATUS_INVALID_ARGUMENT as i32)),
        None => Value::Int(STATUS_INVALID_ARGUMENT as i32),
    }
}

fn as_i64(value: &Value) -> i64 {
    match value {
        Value::Int(v) => *v as i64,
        Value::Long(v) => *v,
        _ => 0,
    }
}

fn status_from_bool(value: Value) -> i64 {
    if matches!(value, Value::Bool(true)) {
        STATUS_OK
    } else {
        STATUS_INVALID_ARGUMENT
    }
}

/// Whether this host can open an OS window. The bytecode VM never can; the
/// native host answers from its platform backend.
pub fn window_backend_available() -> bool {
    #[cfg(windows)]
    {
        true
    }
    #[cfg(not(windows))]
    {
        matches!(call("Graphics_windowIsAvailable", &[]), Value::Bool(true))
    }
}

/// Create a host window.
///
/// A non-positive size is a release request: it closes any open window and
/// returns `STATUS_OK`, or `STATUS_INVALID_ARGUMENT` when none is open. This
/// is how `tt::graphics::Window.close()` reaches the host without a separate
/// native name. Positive sizes open a window on Windows; elsewhere every
/// valid request reports `STATUS_BACKEND_UNAVAILABLE`.
pub fn window_create(width: i64, height: i64) -> i64 {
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
        if win32::create(width as i32, height as i32, true) {
            STATUS_OK
        } else {
            STATUS_BACKEND_UNAVAILABLE
        }
    }
    #[cfg(not(windows))]
    {
        match call("Graphics_windowCreate", &[Value::Long(width), Value::Long(height)]) {
            Value::String(message) if message.as_str() == WINDOW_BACKEND_UNAVAILABLE => {
                STATUS_BACKEND_UNAVAILABLE
            }
            Value::String(_) => STATUS_INVALID_ARGUMENT,
            _ => STATUS_OK,
        }
    }
}

/// Copy a pixel buffer into the host window and repaint it.
pub fn window_present(handle: i64) -> i64 {
    #[cfg(windows)]
    {
        win32::present(handle)
    }
    #[cfg(not(windows))]
    {
        let _ = handle;
        STATUS_BACKEND_UNAVAILABLE
    }
}

/// Whether a host window is currently open.
pub fn window_is_open() -> bool {
    #[cfg(windows)]
    {
        win32::is_open()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Destroy the host window, if any.
pub fn window_close() -> i64 {
    #[cfg(windows)]
    {
        if win32::close() {
            STATUS_OK
        } else {
            STATUS_INVALID_ARGUMENT
        }
    }
    #[cfg(not(windows))]
    {
        STATUS_BACKEND_UNAVAILABLE
    }
}

/// Enqueue a synthetic input code (an integer event tag chosen by `.tr`).
///
/// While a window is open, codes of the form `PRESENT_BASE - handle` are
/// consumed as a present request for that pixel buffer.
pub fn input_push(code: i64) {
    #[cfg(windows)]
    if code <= PRESENT_BASE && win32::is_open() {
        let handle = PRESENT_BASE - code;
        if win32::present(handle) == STATUS_OK {
            return;
        }
    }
    let _ = call("Graphics_inputPush", &[Value::Long(code)]);
}

/// Pump host messages, then remove and return the oldest input code, or `0`
/// when no event is pending.
pub fn input_poll() -> i64 {
    #[cfg(windows)]
    win32::pump();
    as_i64(&call("Graphics_inputPoll", &[]))
}

/// Allocate a zero-filled RGBA buffer and return its positive handle.
pub fn buffer_create(width: i64, height: i64) -> i64 {
    let value = call("Graphics_bufferCreate", &[Value::Long(width), Value::Long(height)]);
    let handle = as_i64(&value);
    if matches!(value, Value::Long(_)) && handle > 0 {
        handle
    } else {
        STATUS_INVALID_ARGUMENT
    }
}

/// Release a buffer. Returns `STATUS_OK`, or `STATUS_INVALID_ARGUMENT` for an
/// unknown or already destroyed handle.
pub fn buffer_destroy(handle: i64) -> i64 {
    status_from_bool(call("Graphics_bufferDestroy", &[Value::Long(handle)]))
}

/// Set one pixel. Coordinates are checked; out-of-range writes are rejected.
pub fn buffer_set(handle: i64, x: i64, y: i64, rgba: i64) -> i64 {
    status_from_bool(call(
        "Graphics_bufferSet",
        &[
            Value::Long(handle),
            Value::Long(x),
            Value::Long(y),
            Value::Long(rgba),
        ],
    ))
}

/// Read one packed RGBA pixel. Returns `STATUS_INVALID_ARGUMENT` for an
/// unknown handle or out-of-range coordinates.
pub fn buffer_get(handle: i64, x: i64, y: i64) -> i64 {
    match call(
        "Graphics_bufferGet",
        &[Value::Long(handle), Value::Long(x), Value::Long(y)],
    ) {
        Value::Long(pixel) => pixel as u32 as i64,
        _ => STATUS_INVALID_ARGUMENT,
    }
}

/// Fill the whole buffer with one packed RGBA color.
pub fn buffer_clear(handle: i64, rgba: i64) -> i64 {
    status_from_bool(call(
        "Graphics_bufferClear",
        &[Value::Long(handle), Value::Long(rgba)],
    ))
}

/// Buffer width, or `STATUS_INVALID_ARGUMENT` for an unknown handle.
pub fn buffer_width(handle: i64) -> i64 {
    match call("Graphics_bufferWidth", &[Value::Long(handle)]) {
        Value::Long(width) if width >= 0 => width,
        _ => STATUS_INVALID_ARGUMENT,
    }
}

/// Buffer height, or `STATUS_INVALID_ARGUMENT` for an unknown handle.
pub fn buffer_height(handle: i64) -> i64 {
    match call("Graphics_bufferHeight", &[Value::Long(handle)]) {
        Value::Int(height) if height >= 0 => height as i64,
        _ => STATUS_INVALID_ARGUMENT,
    }
}

#[cfg(windows)]
mod win32 {
    //! Minimal user32/gdi32 bindings. Declared here instead of adding a
    //! dependency: the system import libraries ship with the MSVC toolchain
    //! the workspace already links against.

    use super::{
        call, STATUS_BACKEND_UNAVAILABLE, STATUS_INVALID_ARGUMENT, STATUS_OK, WINDOW_CLOSED,
    };
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use trc::bytecode::value::Value;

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
        let class_name = wide("TitrateWindow");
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

    pub(super) fn create(width: i32, height: i32, visible: bool) -> bool {
        ensure_class();
        close();
        let class_name = wide("TitrateWindow");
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

    /// Read a pixel buffer through the shared VM store. Each pixel is one
    /// native call, so this is linear in the canvas size.
    fn read_buffer(handle: i64) -> Option<(i32, i32, Vec<u32>)> {
        let width = match call("Graphics_bufferWidth", &[Value::Long(handle)]) {
            Value::Long(width) if width > 0 => width as i32,
            _ => return None,
        };
        let height = match call("Graphics_bufferHeight", &[Value::Long(handle)]) {
            Value::Int(height) if height > 0 => height,
            _ => return None,
        };
        let mut pixels = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height as i64 {
            for x in 0..width as i64 {
                match call(
                    "Graphics_bufferGet",
                    &[Value::Long(handle), Value::Long(x), Value::Long(y)],
                ) {
                    Value::Long(pixel) => pixels.push(rgba_to_bgr(pixel as u32)),
                    _ => return None,
                }
            }
        }
        Some((width, height, pixels))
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
                    let _ = call("Graphics_inputPush", &[Value::Long(WINDOW_CLOSED)]);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn vm(name: &str, args: &[Value]) -> Value {
        (lookup_builtin_native(name).unwrap())(args).unwrap()
    }

    fn vm_int(value: &Value) -> i64 {
        match value {
            Value::Int(v) => *v as i64,
            Value::Long(v) => *v,
            _ => panic!("expected an integer result"),
        }
    }

    fn vm_text(value: &Value) -> String {
        match value {
            Value::String(s) => s.to_string(),
            _ => panic!("expected a string result"),
        }
    }

    #[test]
    fn window_backend_reports_the_platform() {
        // The host's answer is this machine's truth; never assert a specific one.
        let available = window_backend_available();

        // The bytecode VM must report exactly the host's platform backend.
        assert_eq!(
            matches!(vm("Graphics_windowIsAvailable", &[]), Value::Bool(true)),
            available,
            "the VM must mirror the host's window availability"
        );

        // Invalid sizes are rejected identically by both layers, whatever the
        // backend can do.
        assert_eq!(window_create(0, 240), STATUS_INVALID_ARGUMENT);
        assert_eq!(
            vm_text(&vm(
                "Graphics_windowCreate",
                &[Value::Long(0), Value::Long(240)]
            )),
            "invalid window size"
        );

        if !available {
            // No backend: both layers report it with the documented error.
            assert_eq!(window_create(48, 32), STATUS_BACKEND_UNAVAILABLE);
            assert_eq!(
                vm_text(&vm(
                    "Graphics_windowCreate",
                    &[Value::Long(48), Value::Long(32)]
                )),
                WINDOW_BACKEND_UNAVAILABLE
            );
            assert!(!window_is_open());
            return;
        }

        // A backend is claimed: on an interactive desktop a window opens and
        // closes, while a headless session may still fail to create one. Both
        // are documented outcomes; neither is a panic.
        match window_create(48, 32) {
            STATUS_OK => {
                assert!(window_is_open());
                // A zero-size create is the documented release request.
                assert_eq!(window_create(0, 0), STATUS_OK);
                assert!(!window_is_open());
            }
            STATUS_BACKEND_UNAVAILABLE => {
                assert!(!window_is_open());
            }
            other => panic!("unexpected window_create status: {other}"),
        }
    }

    #[cfg(windows)]
    #[test]
    fn hidden_window_is_created_queried_and_destroyed() {
        assert_eq!(window_create(48, 32), STATUS_OK);
        assert!(window_is_open());

        // Presenting without a canvas is rejected, and a real buffer paints.
        assert_eq!(window_present(i64::MAX), STATUS_INVALID_ARGUMENT);
        let canvas = buffer_create(4, 3);
        assert!(canvas > 0);
        assert_eq!(buffer_set(canvas, 1, 1, 0xFF0000FF), STATUS_OK);
        assert_eq!(window_present(canvas), STATUS_OK);
        assert_eq!(buffer_destroy(canvas), STATUS_OK);

        // A zero-size create is the documented release request.
        assert_eq!(window_create(0, 0), STATUS_OK);
        assert!(!window_is_open());
        assert_eq!(window_create(0, 0), STATUS_INVALID_ARGUMENT);
    }

    #[cfg(windows)]
    #[test]
    fn closing_the_window_delivers_the_closed_event_once() {
        assert_eq!(window_create(32, 24), STATUS_OK);
        assert!(win32::post_close());
        assert_eq!(input_poll(), WINDOW_CLOSED);
        assert_eq!(input_poll(), 0);
        assert!(!window_is_open());
    }

    #[cfg(windows)]
    #[test]
    fn present_code_is_consumed_by_an_open_window() {
        assert_eq!(window_create(32, 24), STATUS_OK);
        let canvas = buffer_create(2, 2);
        input_push(PRESENT_BASE - canvas);
        // The present request never enters the input queue.
        assert_eq!(input_poll(), 0);
        input_push(65);
        assert_eq!(input_poll(), 65);
        assert_eq!(window_close(), STATUS_OK);
        assert_eq!(buffer_destroy(canvas), STATUS_OK);
    }

    #[test]
    fn buffer_state_matches_across_dispatch_layers() {
        let handle = buffer_create(4, 3);
        assert!(handle > 0);
        assert!(vm_int(&vm(
            "Graphics_bufferCreate",
            &[Value::Long(4), Value::Long(3)]
        )) > 0);

        let color = 0x01020304i64;
        assert_eq!(buffer_set(handle, 2, 1, color), STATUS_OK);
        assert_eq!(buffer_get(handle, 2, 1), color);

        let opaque = 0xAABBCCDDi64;
        assert!(matches!(
            vm(
                "Graphics_bufferSet",
                &[
                    Value::Long(handle),
                    Value::Long(2),
                    Value::Long(1),
                    Value::Long(opaque),
                ]
            ),
            Value::Bool(true)
        ));
        assert_eq!(buffer_get(handle, 2, 1), opaque as u32 as i64);
        // The VM keeps .tr colors in their sign-extended i32 shape.
        assert_eq!(
            vm_int(&vm(
                "Graphics_bufferGet",
                &[Value::Long(handle), Value::Long(2), Value::Long(1)]
            )),
            opaque as i32 as i64
        );

        assert_eq!(buffer_width(handle), 4);
        assert_eq!(
            vm_int(&vm("Graphics_bufferWidth", &[Value::Long(handle)])),
            4
        );
        assert_eq!(buffer_height(handle), 3);
        assert_eq!(
            vm_int(&vm("Graphics_bufferHeight", &[Value::Long(handle)])),
            3
        );

        assert_eq!(buffer_set(handle, 4, 1, color), STATUS_INVALID_ARGUMENT);
        assert!(matches!(
            vm(
                "Graphics_bufferSet",
                &[
                    Value::Long(handle),
                    Value::Long(4),
                    Value::Long(1),
                    Value::Long(color),
                ]
            ),
            Value::Bool(false)
        ));

        assert_eq!(buffer_clear(handle, 0), STATUS_OK);
        assert_eq!(buffer_get(handle, 2, 1), 0);
        assert_eq!(buffer_destroy(handle), STATUS_OK);
        assert_eq!(buffer_get(handle, 2, 1), STATUS_INVALID_ARGUMENT);
        assert_eq!(
            vm_int(&vm(
                "Graphics_bufferGet",
                &[Value::Long(handle), Value::Long(2), Value::Long(1)]
            )),
            -1
        );
    }

    #[test]
    fn input_queue_matches_across_dispatch_layers() {
        input_push(7);
        vm("Graphics_inputPush", &[Value::Long(9)]);
        assert_eq!(input_poll(), 7);
        assert_eq!(vm_int(&vm("Graphics_inputPoll", &[])), 9);

        // Zero is a real event; it must not block the events behind it.
        vm("Graphics_inputPush", &[Value::Long(0)]);
        input_push(11);
        assert_eq!(vm_int(&vm("Graphics_inputPoll", &[])), 0);
        assert_eq!(input_poll(), 11);
        assert_eq!(vm_int(&vm("Graphics_inputPoll", &[])), 0);
        assert_eq!(input_poll(), 0);
    }

    #[test]
    fn oversized_buffer_is_rejected_by_both() {
        let oversized = ((1usize << 24) + 1) as i64;
        assert_eq!(buffer_create(oversized, 1), STATUS_INVALID_ARGUMENT);
        assert!(matches!(
            vm("Graphics_bufferCreate", &[Value::Long(oversized), Value::Long(1)]),
            Value::Int(-2)
        ));
    }
}

