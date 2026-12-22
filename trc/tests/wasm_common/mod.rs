#![allow(dead_code)]
//! Shared host runtime for the WASM parity tests.
//!
//! Implements the `env` import contract declared in
//! `trc/src/codegen/wasm/runtime.rs` and mirrors the bytecode VM's
//! `Value::display_string` semantics so output comparisons are exact.

use std::collections::HashMap;
use std::io::{Read as IoRead, Write as IoWrite};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;
use wasmi::{Caller, Linker, Val};

const HTTP_FIXTURE_URL: &str = "http://titrate.invalid/fixture";

fn http_fixture_body(url: &str, method: &str) -> String {
    if url.starts_with(HTTP_FIXTURE_URL) {
        format!("fixture:{}", method)
    } else {
        String::new()
    }
}

/// Start a loopback echo fixture. Both the bytecode VM and the WASM host
/// connect to this same server, so their socket output is byte-for-byte equal.
pub fn start_echo_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback echo fixture");
    let port = listener.local_addr().expect("local addr").port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 1024];
                while let Ok(n) = stream.read(&mut buf) {
                    if n == 0 || stream.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            });
        }
    });
    port
}

const TAG_I64: i32 = 0;
const TAG_F64: i32 = 1;
const TAG_BOOL: i32 = 2;
const TAG_STR: i32 = 3;
const TAG_OBJ: i32 = 4;

#[derive(Clone)]
pub enum HV {
    Void,
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Obj(usize),
    Closure(u32),
}

pub enum HObj {
    Class {
        name: String,
        fields: HashMap<String, HV>,
        order: Vec<String>,
    },
    List(Vec<HV>),
    Map(Vec<(HV, HV)>),
    Tuple(Vec<HV>),
    Enum {
        ename: String,
        variant: String,
        fields: Vec<HV>,
    },
    Result {
        ok: bool,
        val: HV,
    },
    Closure,
    Null,
    Boxed(HV),
}

#[derive(Default)]
pub struct Host {
    pub output: Vec<String>,
    pub objects: Vec<HObj>,
    pub error: Option<HV>,
    pub div_error: bool,
    pub root: PathBuf,
    pub next_socket: i64,
    pub next_net: i64,
    pub next_udp: i64,
    pub sockets: HashMap<i64, TcpStream>,
    pub net_sockets: HashMap<i64, TcpStream>,
}

impl HV {
    fn display(&self, host: &Host) -> String {
        match self {
            HV::Void => "void".to_string(),
            HV::Int(v) => v.to_string(),
            HV::Float(v) => v.to_string(),
            HV::Bool(b) => b.to_string(),
            HV::Str(s) => s.clone(),
            HV::Obj(i) => display_obj(&host.objects[*i], host),
            HV::Closure(code) => format!("<closure #{}>", code),
        }
    }

    fn eq(&self, other: &HV) -> bool {
        match (self, other) {
            (HV::Int(a), HV::Int(b)) => a == b,
            (HV::Float(a), HV::Float(b)) => a.to_bits() == b.to_bits(),
            (HV::Bool(a), HV::Bool(b)) => a == b,
            (HV::Str(a), HV::Str(b)) => a == b,
            (HV::Obj(a), HV::Obj(b)) => a == b,
            (HV::Void, HV::Void) => true,
            _ => false,
        }
    }
}

fn display_obj(obj: &HObj, host: &Host) -> String {
    match obj {
        HObj::Class { name, fields, order: _ } => {
            // Match the bytecode VM, which sorts class fields by name.
            let mut keys: Vec<&String> = fields.keys().collect();
            keys.sort();
            let items: Vec<String> = keys
                .into_iter()
                .filter_map(|k| fields.get(k).map(|v| format!("{}: {}", k, v.display(host))))
                .collect();
            format!("{}({})", name, items.join(", "))
        }
        HObj::List(elems) => {
            let items: Vec<String> = elems.iter().map(|e| e.display(host)).collect();
            format!("[{}]", items.join(", "))
        }
        HObj::Map(entries) => {
            let items: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("{}: {}", k.display(host), v.display(host)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
        HObj::Tuple(elems) => {
            let items: Vec<String> = elems.iter().map(|e| e.display(host)).collect();
            format!("({})", items.join(", "))
        }
        HObj::Enum { variant, fields, .. } => {
            if fields.is_empty() {
                variant.clone()
            } else {
                let items: Vec<String> = fields.iter().map(|e| e.display(host)).collect();
                format!("{}({})", variant, items.join(", "))
            }
        }
        HObj::Result { ok, val } => {
            if *ok {
                format!("Ok({})", val.display(host))
            } else {
                format!("Err({})", val.display(host))
            }
        }
        HObj::Closure => "<closure>".to_string(),
        HObj::Null => "null".to_string(),
        HObj::Boxed(v) => v.display(host),
    }
}

fn json_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn json_ser_hv(v: &HV, host: &Host) -> String {
    match v {
        HV::Void => "null".to_string(),
        HV::Int(n) => n.to_string(),
        HV::Float(f) => f.to_string(),
        HV::Bool(b) => b.to_string(),
        HV::Str(s) => json_quote(s),
        HV::Obj(i) => json_ser_obj(&host.objects[*i], host),
        HV::Closure(_) => "null".to_string(),
    }
}

fn json_ser_obj(obj: &HObj, host: &Host) -> String {
    match obj {
        HObj::Map(entries) => {
            let items: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("{}: {}", json_quote(&k.display(host)), json_ser_hv(v, host)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
        HObj::List(elems) => {
            let items: Vec<String> = elems.iter().map(|e| json_ser_hv(e, host)).collect();
            format!("{{\"_elements\": [{}]}}", items.join(", "))
        }
        HObj::Null => "null".to_string(),
        HObj::Boxed(v) => json_ser_hv(v, host),
        other => json_quote(&display_obj(other, host)),
    }
}

fn from_parts(c: &Caller<'_, Host>, t: i32, i: i64, f: f64, p: i32) -> HV {
    match t {
        TAG_I64 => HV::Int(i),
        TAG_F64 => HV::Float(f),
        TAG_BOOL => HV::Bool(p != 0),
        TAG_STR => HV::Str(read_str(c, p)),
        TAG_OBJ => HV::Obj((p - 1) as usize),
        _ => HV::Void,
    }
}

fn cvt_i64(_: &mut Caller<'_, Host>, v: HV) -> i64 {
    match v { HV::Int(x) => x, _ => 0 }
}
fn cvt_f64(_: &mut Caller<'_, Host>, v: HV) -> f64 {
    match v { HV::Float(x) => x, _ => 0.0 }
}
fn cvt_bool(_: &mut Caller<'_, Host>, v: HV) -> i32 {
    match v { HV::Bool(x) => x as i32, HV::Int(x) => (x != 0) as i32, _ => 0 }
}
fn cvt_str(c: &mut Caller<'_, Host>, v: HV) -> i32 {
    match v { HV::Str(s) => alloc_str(c, &s), _ => 0 }
}
fn cvt_obj(_: &mut Caller<'_, Host>, v: HV) -> i32 {
    match v { HV::Obj(x) => (x + 1) as i32, _ => 0 }
}
fn key_str(c: &Caller<'_, Host>, p: i32) -> HV {
    HV::Str(read_str(c, p))
}
fn key_i64(_: &Caller<'_, Host>, k: i64) -> HV {
    HV::Int(k)
}

/// Numeric view used by `ArrayList.sort`, mirroring the VM's `Value::to_f64`
/// fallback for non-string elements.
fn hv_num(v: &HV) -> f64 {
    match v {
        HV::Int(x) => *x as f64,
        HV::Float(x) => *x,
        HV::Str(s) => s
            .parse::<f64>()
            .or_else(|_| s.parse::<i64>().map(|n| n as f64))
            .unwrap_or(0.0),
        _ => 0.0,
    }
}

pub fn read_str(caller: &Caller<'_, Host>, ptr: i32) -> String {
    let mem = caller
        .get_export("memory")
        .expect("module must export memory")
        .into_memory()
        .expect("memory export");
    let mut len_buf = [0u8; 4];
    mem.read(caller, ptr as usize, &mut len_buf).expect("read length");
    let len = i32::from_le_bytes(len_buf) as usize;
    let mut buf = vec![0u8; len];
    mem.read(caller, ptr as usize + 4, &mut buf).expect("read bytes");
    String::from_utf8_lossy(&buf).into_owned()
}

fn file_path(c: &Caller<'_, Host>, ptr: i32) -> PathBuf {
    let name = read_str(c, ptr);
    let p = Path::new(&name);
    if p.is_absolute() || c.data().root.as_os_str().is_empty() {
        p.to_path_buf()
    } else {
        c.data().root.join(p)
    }
}

pub fn alloc_str(caller: &mut Caller<'_, Host>, s: &str) -> i32 {
    let bytes = s.as_bytes();
    let global = caller
        .get_export("heap_ptr")
        .expect("module must export heap_ptr")
        .into_global()
        .expect("global export");
    let ptr = global.get(&*caller).i32().expect("heap_ptr is i32");
    let mem = caller
        .get_export("memory")
        .expect("module must export memory")
        .into_memory()
        .expect("memory export");
    let end = ptr as usize + 4 + bytes.len();
    if end > mem.data_size(&*caller) {
        let pages = end.div_ceil(65_536);
        let current = mem.size(&*caller);
        mem.grow(&mut *caller, (pages as u64) - current)
            .expect("memory growth");
    }
    mem.write(&mut *caller, ptr as usize, &(bytes.len() as i32).to_le_bytes())
        .expect("write length");
    mem.write(&mut *caller, ptr as usize + 4, bytes).expect("write bytes");
    let next = (end + 3) & !3;
    global
        .set(&mut *caller, Val::I32(next as i32))
        .expect("update heap_ptr");
    ptr
}

fn obj_at<T>(f: impl FnOnce(&HObj) -> T, host: &Host, handle: i32) -> T {
    f(&host.objects[(handle - 1) as usize])
}

fn obj_at_mut<T>(f: impl FnOnce(&mut HObj) -> T, host: &mut Host, handle: i32) -> T {
    f(&mut host.objects[(handle - 1) as usize])
}

fn class_field_mut<'a>(host: &'a mut Host, handle: i32, name: &str) -> &'a mut HashMap<String, HV> {
    let idx = (handle - 1) as usize;
    match &mut host.objects[idx] {
        HObj::Class { fields, order, .. } => {
            if !fields.contains_key(name) {
                order.push(name.to_string());
            }
            fields
        }
        _ => panic!("field access on non-class object"),
    }
}

fn class_field(host: &Host, handle: i32, name: &str) -> HV {
    let idx = (handle - 1) as usize;
    match &host.objects[idx] {
        HObj::Class { fields, .. } => fields.get(name).cloned().unwrap_or(HV::Void),
        _ => HV::Void,
    }
}

pub fn register_host(linker: &mut Linker<Host>) {
    macro_rules! reg {
        ($name:expr, $closure:expr) => {
            linker.func_wrap("env", $name, $closure).unwrap();
        };
    }

    reg!("print", |mut c: Caller<'_, Host>, p: i32| {
        let s = read_str(&c, p);
        c.data_mut().output.push(s);
    });
    reg!("print_raw", |mut c: Caller<'_, Host>, p: i32| {
        let s = read_str(&c, p);
        let out = &mut c.data_mut().output;
        if out.is_empty() {
            out.push(s);
        } else {
            out.last_mut().unwrap().push_str(&s);
        }
    });
    reg!("print_i64", |mut c: Caller<'_, Host>, v: i64| {
        c.data_mut().output.push(v.to_string());
    });
    reg!("print_f64", |mut c: Caller<'_, Host>, v: f64| {
        c.data_mut().output.push(v.to_string());
    });
    reg!("print_bool", |mut c: Caller<'_, Host>, v: i32| {
        c.data_mut()
            .output
            .push(if v != 0 { "true" } else { "false" }.to_string());
    });
    reg!("print_char", |mut c: Caller<'_, Host>, v: i32| {
        let ch = char::from_u32(v as u32).unwrap_or('\u{FFFD}');
        c.data_mut().output.push(ch.to_string());
    });
    reg!("concat", |mut c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        let s = read_str(&c, a) + &read_str(&c, b);
        alloc_str(&mut c, &s)
    });
    reg!("str_eq", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        (read_str(&c, a) == read_str(&c, b)) as i32
    });
    reg!("str_lt", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        (read_str(&c, a).as_bytes() < read_str(&c, b).as_bytes()) as i32
    });
    reg!("str_le", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        (read_str(&c, a).as_bytes() <= read_str(&c, b).as_bytes()) as i32
    });
    reg!("str_gt", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        (read_str(&c, a).as_bytes() > read_str(&c, b).as_bytes()) as i32
    });
    reg!("str_ge", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        (read_str(&c, a).as_bytes() >= read_str(&c, b).as_bytes()) as i32
    });
    reg!("str_len", |c: Caller<'_, Host>, a: i32| -> i32 {
        read_str(&c, a).chars().count() as i32
    });
    reg!("str_char_at", |mut c: Caller<'_, Host>, a: i32, idx: i32| -> i32 {
        let s = read_str(&c, a);
        let ch = s.chars().nth(idx as usize).map(String::from).unwrap_or_default();
        alloc_str(&mut c, &ch)
    });
    reg!(
        "str_substring",
        |mut c: Caller<'_, Host>, a: i32, start: i32, end: i32| -> Result<i32, wasmi::Error> {
            let s = read_str(&c, a);
            let chars: Vec<char> = s.chars().collect();
            // Character offsets, matching String.charAt and String.length.
            // Out-of-range ends clamp, like the stdlib String.substring.
            if start < 0 || end < 0 {
                // A host function must not panic: wasmi calls it through a
                // non-unwinding boundary. Return a trap the test can observe.
                return Err(wasmi::Error::new(format!(
                    "String_substring: invalid range {}..{}",
                    start, end
                )));
            }
            let start = (start as usize).min(chars.len());
            let end = (end as usize).min(chars.len());
            let out: String = if start < end {
                chars[start..end].iter().collect()
            } else {
                String::new()
            };
            Ok(alloc_str(&mut c, &out))
        }
    );
    reg!("str_substring_to_end", |mut c: Caller<'_, Host>, a: i32, start: i32| -> Result<i32, wasmi::Error> {
        let s = read_str(&c, a);
        let chars: Vec<char> = s.chars().collect();
        let len = chars.len() as i32;
        if start < 0 {
            return Err(wasmi::Error::new(format!(
                "String_substring: invalid range {}..{}",
                start, len
            )));
        }
        let start = (start as usize).min(chars.len());
        let out: String = chars[start..].iter().collect();
        Ok(alloc_str(&mut c, &out))
    });
    reg!("str_index_of", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        let hay = read_str(&c, a);
        match hay.find(&read_str(&c, b)) {
            // Character offset, matching the VM native.
            Some(byte) => hay[..byte].chars().count() as i32,
            None => -1,
        }
    });
    reg!("str_index_of_from", |c: Caller<'_, Host>, a: i32, b: i32, start: i32| -> i32 {
        let hay = read_str(&c, a);
        let needle = read_str(&c, b);
        let char_start = if start < 0 { 0 } else { start as usize };
        let byte_start = hay
            .char_indices()
            .nth(char_start)
            .map(|(byte, _)| byte)
            .unwrap_or(hay.len());
        match hay[byte_start..].find(&needle) {
            Some(pos) => hay[..byte_start + pos].chars().count() as i32,
            None => -1,
        }
    });
    reg!("str_last_index_of", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        let hay = read_str(&c, a);
        match hay.rfind(&read_str(&c, b)) {
            Some(byte) => hay[..byte].chars().count() as i32,
            None => -1,
        }
    });
    reg!("str_upper", |mut c: Caller<'_, Host>, a: i32| -> i32 {
        let s = read_str(&c, a).to_uppercase();
        alloc_str(&mut c, &s)
    });
    reg!("str_lower", |mut c: Caller<'_, Host>, a: i32| -> i32 {
        let s = read_str(&c, a).to_lowercase();
        alloc_str(&mut c, &s)
    });
    reg!("str_trim", |mut c: Caller<'_, Host>, a: i32| -> i32 {
        let s = read_str(&c, a).trim().to_string();
        alloc_str(&mut c, &s)
    });
    reg!("str_trim_start", |mut c: Caller<'_, Host>, a: i32| -> i32 {
        let s = read_str(&c, a).trim_start().to_string();
        alloc_str(&mut c, &s)
    });
    reg!("str_trim_end", |mut c: Caller<'_, Host>, a: i32| -> i32 {
        let s = read_str(&c, a).trim_end().to_string();
        alloc_str(&mut c, &s)
    });
    macro_rules! str_pad {
        ($name:expr, $left:expr) => {
            reg!($name, |mut c: Caller<'_, Host>, a: i32, width: i64, p: i32| -> i32 {
                let s = read_str(&c, a);
                let pad = read_str(&c, p);
                let ch = pad.chars().next().unwrap_or(' ');
                let count = (width.max(0) as usize).saturating_sub(s.chars().count());
                let padding: String = std::iter::repeat_n(ch, count).collect();
                let out = if $left {
                    format!("{}{}", padding, s)
                } else {
                    format!("{}{}", s, padding)
                };
                alloc_str(&mut c, &out)
            });
        };
    }
    str_pad!("str_pad_left", true);
    str_pad!("str_pad_right", false);
    reg!("str_starts_with", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        read_str(&c, a).starts_with(&read_str(&c, b)) as i32
    });
    reg!("str_ends_with", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        read_str(&c, a).ends_with(&read_str(&c, b)) as i32
    });
    reg!("str_split", |mut c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        let s = read_str(&c, a);
        let delim = read_str(&c, b);
        // Matches the VM, which uses Rust's `str::split` (trailing empties kept).
        let parts: Vec<HV> = s.split(delim.as_str()).map(|p| HV::Str(p.to_string())).collect();
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::List(parts));
        h as i32
    });
    reg!("str_replace", |mut c: Caller<'_, Host>, a: i32, b: i32, d: i32| -> i32 {
        let s = read_str(&c, a).replace(&read_str(&c, b), &read_str(&c, d));
        alloc_str(&mut c, &s)
    });
    reg!("str_contains", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        read_str(&c, a).contains(&read_str(&c, b)) as i32
    });
    reg!("str_compare", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        // `Ordering as i32` is -1/0/1, matching the VM's String.compareTo.
        read_str(&c, a).cmp(&read_str(&c, b)) as i32
    });
    reg!("str_is_empty", |c: Caller<'_, Host>, a: i32| -> i32 {
        read_str(&c, a).is_empty() as i32
    });
    reg!("str_repeat", |mut c: Caller<'_, Host>, a: i32, n: i32| -> i32 {
        let s = read_str(&c, a);
        let out = if n <= 0 { String::new() } else { s.repeat(n as usize) };
        alloc_str(&mut c, &out)
    });
    reg!("to_string_i64", |mut c: Caller<'_, Host>, v: i64| -> i32 {
        alloc_str(&mut c, &v.to_string())
    });
    reg!("to_string_f64", |mut c: Caller<'_, Host>, v: f64| -> i32 {
        alloc_str(&mut c, &v.to_string())
    });
    reg!("to_string_bool", |mut c: Caller<'_, Host>, v: i32| -> i32 {
        alloc_str(&mut c, if v != 0 { "true" } else { "false" })
    });
    reg!("to_string_char", |mut c: Caller<'_, Host>, v: i32| -> i32 {
        let ch = char::from_u32(v as u32).unwrap_or('\u{FFFD}');
        alloc_str(&mut c, &ch.to_string())
    });
    reg!("to_char", |_: Caller<'_, Host>, v: i32| -> i32 {
        // The VM maps an invalid scalar value to '\0'.
        char::from_u32(v as u32).map(|c| c as i32).unwrap_or(0)
    });
    reg!("parse_int", |c: Caller<'_, Host>, p: i32| -> i64 {
        read_str(&c, p).trim().parse::<i64>().unwrap_or(0)
    });
    reg!("parse_double", |c: Caller<'_, Host>, p: i32| -> f64 {
        read_str(&c, p).trim().parse::<f64>().unwrap_or(f64::NAN)
    });
    reg!("fmod", |_: Caller<'_, Host>, a: f64, b: f64| -> f64 { a % b });

    macro_rules! math1 {
        ($name:expr, $f:expr) => {
            linker
                .func_wrap("env", $name, |_: Caller<'_, Host>, x: f64| -> f64 {
                    ($f)(x)
                })
                .unwrap();
        };
    }
    macro_rules! math2 {
        ($name:expr, $f:expr) => {
            linker
                .func_wrap(
                    "env",
                    $name,
                    |_: Caller<'_, Host>, x: f64, y: f64| -> f64 { ($f)(x, y) },
                )
                .unwrap();
        };
    }
    math1!("math_sin", f64::sin);
    math1!("math_cos", f64::cos);
    math1!("math_tan", f64::tan);
    math1!("math_asin", f64::asin);
    math1!("math_acos", f64::acos);
    math1!("math_atan", f64::atan);
    math2!("math_atan2", f64::atan2);
    math1!("math_exp", f64::exp);
    math1!("math_ln", f64::ln);
    math1!("math_log2", f64::log2);
    math1!("math_log10", f64::log10);
    math2!("math_pow", f64::powf);
    math1!("math_cbrt", f64::cbrt);
    math2!("math_hypot", f64::hypot);
    math1!("math_abs", f64::abs);
    math1!("math_floor", f64::floor);
    math1!("math_ceil", f64::ceil);
    math1!("math_round", f64::round);
    math1!("math_sqrt", f64::sqrt);
    reg!("math_gcd", |_: Caller<'_, Host>, a: i64, b: i64| -> i64 {
        let mut x = a as i32;
        if x < 0 { x = -x; }
        let mut y = b as i32;
        if y < 0 { y = -y; }
        while y != 0 {
            let t = y;
            y = x % y;
            x = t;
        }
        x as i64
    });
    reg!("math_lcm", |_: Caller<'_, Host>, a: i64, b: i64| -> i64 {
        let (a, b) = (a as i32, b as i32);
        if a == 0 || b == 0 {
            return 0;
        }
        let mut x = a;
        if x < 0 { x = -x; }
        let mut y = b;
        if y < 0 { y = -y; }
        while y != 0 {
            let t = y;
            y = x % y;
            x = t;
        }
        let mut r = (a / x) * b;
        if r < 0 { r = -r; }
        r as i64
    });
    reg!("math_abs_int", |_: Caller<'_, Host>, x: i64| -> i64 {
        // i64::MIN.abs() overflows; the VM saturates to i64::MAX.
        if x == i64::MIN { i64::MAX } else { x.abs() }
    });
    math1!("math_next_up", f64::next_up);
    math1!("math_next_down", f64::next_down);
    reg!("math_ulp", |_: Caller<'_, Host>, x: f64| -> f64 {
        let x = x.abs();
        if x == 0.0 {
            f64::MIN_POSITIVE
        } else {
            let exp = x.log2().floor() as i32;
            2f64.powi(exp) * f64::EPSILON
        }
    });
    reg!("math_get_exponent", |_: Caller<'_, Host>, x: f64| -> i64 {
        if x == 0.0 || !x.is_finite() {
            i64::MIN
        } else {
            x.abs().log2().floor() as i64
        }
    });
    reg!("math_scalb", |_: Caller<'_, Host>, x: f64, n: i32| -> f64 {
        x * 2f64.powi(n)
    });
    reg!("math_fma", |_: Caller<'_, Host>, a: f64, b: f64, c: f64| -> f64 {
        a.mul_add(b, c)
    });
    reg!("math_factorial", |_: Caller<'_, Host>, n: i64| -> i64 {
        let n = n as i32;
        if n < 0 { return 0; }
        if n <= 1 { return 1; }
        let mut r: i64 = 1;
        let mut i: i32 = 2;
        while i <= n {
            r = r * (i as i64);
            i += 1;
        }
        r
    });

    // --- objects -------------------------------------------------------------
    reg!("obj_new", |mut c: Caller<'_, Host>| -> i32 {
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::Class {
            name: "Object".to_string(),
            fields: HashMap::new(),
            order: vec![],
        });
        h as i32
    });
    reg!("obj_named_new", |mut c: Caller<'_, Host>, np: i32| -> i32 {
        let n = read_str(&c, np);
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::Class {
            name: n,
            fields: HashMap::new(),
            order: vec![],
        });
        h as i32
    });
    reg!("obj_class", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let name = obj_at(
            |o| match o {
                HObj::Class { name, .. } => name.clone(),
                HObj::Enum { ename, .. } => ename.clone(),
                _ => String::new(),
            },
            c.data(),
            h,
        );
        alloc_str(&mut c, &name)
    });
    reg!("class_is", |c: Caller<'_, Host>, h: i32, np: i32| -> i32 {
        let cn = obj_at(
            |o| match o {
                HObj::Class { name, .. } => name.clone(),
                HObj::Enum { ename, .. } => ename.clone(),
                _ => String::new(),
            },
            c.data(),
            h,
        );
        let target = read_str(&c, np);
        // Mirror the VM's INSTANCE_OF matching (step_flow.rs): prefix match,
        // module-qualified suffix match, or simple base-name match after
        // stripping a generic specialization and the module prefix.
        let base = cn.split("__").next().unwrap_or(&cn);
        let simple = base.rsplit('.').next().unwrap_or(base);
        let matched = cn.starts_with(&target)
            || cn
                .strip_suffix(&target)
                .is_some_and(|prefix| prefix.ends_with('.'))
            || simple == target;
        i32::from(matched)
    });
    reg!("field_set_i64", |mut c: Caller<'_, Host>, h: i32, np: i32, v: i64| {
        let n = read_str(&c, np);
        class_field_mut(c.data_mut(), h, &n).insert(n, HV::Int(v));
    });
    reg!("field_set_f64", |mut c: Caller<'_, Host>, h: i32, np: i32, v: f64| {
        let n = read_str(&c, np);
        class_field_mut(c.data_mut(), h, &n).insert(n, HV::Float(v));
    });
    reg!("field_set_bool", |mut c: Caller<'_, Host>, h: i32, np: i32, v: i32| {
        let n = read_str(&c, np);
        class_field_mut(c.data_mut(), h, &n).insert(n, HV::Bool(v != 0));
    });
    reg!("field_set_str", |mut c: Caller<'_, Host>, h: i32, np: i32, sp: i32| {
        let n = read_str(&c, np);
        let s = read_str(&c, sp);
        class_field_mut(c.data_mut(), h, &n).insert(n, HV::Str(s));
    });
    reg!("field_set_obj", |mut c: Caller<'_, Host>, h: i32, np: i32, v: i32| {
        let n = read_str(&c, np);
        class_field_mut(c.data_mut(), h, &n).insert(n, HV::Obj((v - 1) as usize));
    });
    reg!("field_get_i64", |c: Caller<'_, Host>, h: i32, np: i32| -> i64 {
        let n = read_str(&c, np);
        match class_field(c.data(), h, &n) {
            HV::Int(v) => v,
            // A closure's code slot is stored as HV::Closure by closure_new.
            HV::Closure(code) => code as i64,
            _ => 0,
        }
    });
    reg!("field_get_f64", |c: Caller<'_, Host>, h: i32, np: i32| -> f64 {
        let n = read_str(&c, np);
        match class_field(c.data(), h, &n) { HV::Float(v) => v, _ => 0.0 }
    });
    reg!("field_get_bool", |c: Caller<'_, Host>, h: i32, np: i32| -> i32 {
        let n = read_str(&c, np);
        match class_field(c.data(), h, &n) { HV::Bool(v) => v as i32, _ => 0 }
    });
    reg!("field_get_str", |mut c: Caller<'_, Host>, h: i32, np: i32| -> i32 {
        let n = read_str(&c, np);
        let s = match class_field(c.data(), h, &n) { HV::Str(s) => s, _ => String::new() };
        alloc_str(&mut c, &s)
    });
    reg!("field_get_obj", |c: Caller<'_, Host>, h: i32, np: i32| -> i32 {
        let n = read_str(&c, np);
        match class_field(c.data(), h, &n) { HV::Obj(v) => (v + 1) as i32, _ => 0 }
    });

    // --- ArrayList ----------------------------------------------------------
    reg!("list_new", |mut c: Caller<'_, Host>| -> i32 {
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::List(vec![]));
        h as i32
    });
    reg!("list_add", |mut c: Caller<'_, Host>, h: i32, t: i32, i: i64, f: f64, p: i32| {
        let v = from_parts(&c, t, i, f, p);
        obj_at_mut(|o| if let HObj::List(xs) = o { xs.push(v) }, c.data_mut(), h);
    });
    reg!("list_set", |mut c: Caller<'_, Host>, h: i32, idx: i64, t: i32, i: i64, f: f64, p: i32| {
        let v = from_parts(&c, t, i, f, p);
        obj_at_mut(|o| if let HObj::List(xs) = o {
            let k = idx as usize;
            if k < xs.len() { xs[k] = v; }
        }, c.data_mut(), h);
    });
    macro_rules! indexed_get {
        ($name:expr, $ty:ty, $cvt:ident, $default:expr) => {
            reg!($name, |mut c: Caller<'_, Host>, h: i32, idx: i64| -> $ty {
                let v = obj_at(|o| match o {
                    HObj::List(xs) => xs.get(idx as usize).cloned(),
                    HObj::Tuple(xs) => xs.get(idx as usize).cloned(),
                    HObj::Enum { fields, .. } => fields.get(idx as usize).cloned(),
                    _ => None,
                }, c.data(), h);
                $cvt(&mut c, v.unwrap_or(HV::Void))
            });
        };
    }
    indexed_get!("list_get_i64", i64, cvt_i64, 0);
    indexed_get!("list_get_f64", f64, cvt_f64, 0.0);
    indexed_get!("list_get_bool", i32, cvt_bool, 0);
    indexed_get!("list_get_str", i32, cvt_str, 0);
    indexed_get!("list_get_obj", i32, cvt_obj, 0);
    indexed_get!("enum_get_i64", i64, cvt_i64, 0);
    indexed_get!("enum_get_f64", f64, cvt_f64, 0.0);
    indexed_get!("enum_get_bool", i32, cvt_bool, 0);
    indexed_get!("enum_get_str", i32, cvt_str, 0);
    indexed_get!("enum_get_obj", i32, cvt_obj, 0);
    indexed_get!("tuple_get_i64", i64, cvt_i64, 0);
    indexed_get!("tuple_get_f64", f64, cvt_f64, 0.0);
    indexed_get!("tuple_get_bool", i32, cvt_bool, 0);
    indexed_get!("tuple_get_str", i32, cvt_str, 0);
    indexed_get!("tuple_get_obj", i32, cvt_obj, 0);
    reg!("list_size", |c: Caller<'_, Host>, h: i32| -> i64 {
        obj_at(|o| match o { HObj::List(xs) => xs.len() as i64, _ => 0 }, c.data(), h)
    });
    reg!("list_contains", |c: Caller<'_, Host>, h: i32, t: i32, i: i64, f: f64, p: i32| -> i32 {
        let v = from_parts(&c, t, i, f, p);
        obj_at(|o| match o {
            HObj::List(xs) => xs.iter().any(|x| x.eq(&v)) as i32,
            _ => 0,
        }, c.data(), h)
    });
    reg!("list_index_of", |c: Caller<'_, Host>, h: i32, t: i32, i: i64, f: f64, p: i32| -> i64 {
        let v = from_parts(&c, t, i, f, p);
        obj_at(|o| match o {
            HObj::List(xs) => xs.iter().position(|x| x.eq(&v)).map(|x| x as i64).unwrap_or(-1),
            _ => -1,
        }, c.data(), h)
    });
    reg!("list_display", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let s = obj_at(|o| display_obj(o, c.data()), c.data(), h);
        alloc_str(&mut c, &s)
    });
    reg!("list_clear", |mut c: Caller<'_, Host>, h: i32| {
        obj_at_mut(|o| if let HObj::List(xs) = o { xs.clear() }, c.data_mut(), h);
    });
    reg!("list_is_empty", |c: Caller<'_, Host>, h: i32| -> i32 {
        obj_at(|o| match o { HObj::List(xs) => xs.is_empty() as i32, _ => 1 }, c.data(), h)
    });
    macro_rules! indexed_remove {
        ($name:expr, $ty:ty, $cvt:ident) => {
            reg!($name, |mut c: Caller<'_, Host>, h: i32, idx: i64| -> $ty {
                let v = obj_at_mut(|o| match o {
                    HObj::List(xs) if idx >= 0 && (idx as usize) < xs.len() => {
                        Some(xs.remove(idx as usize))
                    }
                    _ => None,
                }, c.data_mut(), h);
                $cvt(&mut c, v.unwrap_or(HV::Void))
            });
        };
    }
    indexed_remove!("list_remove_i64", i64, cvt_i64);
    indexed_remove!("list_remove_f64", f64, cvt_f64);
    indexed_remove!("list_remove_bool", i32, cvt_bool);
    indexed_remove!("list_remove_str", i32, cvt_str);
    indexed_remove!("list_remove_obj", i32, cvt_obj);
    macro_rules! list_pop {
        ($name:expr, $ty:ty, $cvt:ident) => {
            reg!($name, |mut c: Caller<'_, Host>, h: i32| -> $ty {
                let v = obj_at_mut(|o| match o {
                    HObj::List(xs) => xs.pop(),
                    _ => None,
                }, c.data_mut(), h);
                $cvt(&mut c, v.unwrap_or(HV::Void))
            });
        };
    }
    list_pop!("list_pop_i64", i64, cvt_i64);
    list_pop!("list_pop_f64", f64, cvt_f64);
    list_pop!("list_pop_bool", i32, cvt_bool);
    list_pop!("list_pop_str", i32, cvt_str);
    list_pop!("list_pop_obj", i32, cvt_obj);
    reg!("list_add_all", |mut c: Caller<'_, Host>, h: i32, other: i32| {
        let src: Vec<HV> = obj_at(
            |o| match o { HObj::List(xs) => xs.clone(), _ => vec![] },
            c.data(), other,
        );
        obj_at_mut(|o| if let HObj::List(xs) = o { xs.extend(src) }, c.data_mut(), h);
    });
    reg!("list_last_index_of", |c: Caller<'_, Host>, h: i32, t: i32, i: i64, f: f64, p: i32| -> i64 {
        let v = from_parts(&c, t, i, f, p);
        obj_at(|o| match o {
            HObj::List(xs) => xs.iter().rposition(|x| x.eq(&v)).map(|x| x as i64).unwrap_or(-1),
            _ => -1,
        }, c.data(), h)
    });
    reg!("list_max_i64", |c: Caller<'_, Host>, h: i32| -> i64 {
        obj_at(|o| match o {
            HObj::List(xs) => xs.iter().filter_map(|x| if let HV::Int(v) = x { Some(*v) } else { None }).max().unwrap_or(0),
            _ => 0,
        }, c.data(), h)
    });
    reg!("list_max_f64", |c: Caller<'_, Host>, h: i32| -> f64 {
        obj_at(|o| match o {
            HObj::List(xs) => xs.iter().filter_map(|x| if let HV::Float(v) = x { Some(*v) } else { None }).fold(f64::NEG_INFINITY, f64::max),
            _ => 0.0,
        }, c.data(), h)
    });
    reg!("list_min_i64", |c: Caller<'_, Host>, h: i32| -> i64 {
        obj_at(|o| match o {
            HObj::List(xs) => xs.iter().filter_map(|x| if let HV::Int(v) = x { Some(*v) } else { None }).min().unwrap_or(0),
            _ => 0,
        }, c.data(), h)
    });
    reg!("list_min_f64", |c: Caller<'_, Host>, h: i32| -> f64 {
        obj_at(|o| match o {
            HObj::List(xs) => xs.iter().filter_map(|x| if let HV::Float(v) = x { Some(*v) } else { None }).fold(f64::INFINITY, f64::min),
            _ => 0.0,
        }, c.data(), h)
    });
    reg!("list_reverse", |mut c: Caller<'_, Host>, h: i32| {
        obj_at_mut(|o| if let HObj::List(xs) = o { xs.reverse() }, c.data_mut(), h);
    });
    reg!("list_sort", |mut c: Caller<'_, Host>, h: i32| {
        obj_at_mut(|o| if let HObj::List(xs) = o {
            // Stable, mirroring the VM: strings lexicographic, others numeric.
            xs.sort_by(|a, b| match (a, b) {
                (HV::Str(x), HV::Str(y)) => x.cmp(y),
                _ => hv_num(a).partial_cmp(&hv_num(b)).unwrap_or(std::cmp::Ordering::Equal),
            })
        }, c.data_mut(), h);
    });
    reg!("list_clone", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let copy = obj_at(|o| match o {
            HObj::List(xs) => HObj::List(xs.clone()),
            _ => HObj::Null,
        }, c.data(), h);
        let nh = c.data().objects.len() + 1;
        c.data_mut().objects.push(copy);
        nh as i32
    });
    reg!("list_sub_list", |mut c: Caller<'_, Host>, h: i32, from: i64, to: i64| -> i32 {
        // The VM clamps both bounds (a negative index wraps to a huge usize,
        // then clamps to len) and yields an empty list when from > to.
        let sub = obj_at(|o| match o {
            HObj::List(xs) => {
                let start = (from as usize).min(xs.len());
                let end = (to as usize).min(xs.len());
                HObj::List(if start <= end { xs[start..end].to_vec() } else { vec![] })
            }
            _ => HObj::List(vec![]),
        }, c.data(), h);
        let nh = c.data().objects.len() + 1;
        c.data_mut().objects.push(sub);
        nh as i32
    });

    // --- dynamic values -----------------------------------------------------
    reg!("null_new", |mut c: Caller<'_, Host>| -> i32 {
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::Null);
        h as i32
    });
    reg!("box_value", |mut c: Caller<'_, Host>, t: i32, i: i64, f: f64, p: i32| -> i32 {
        let v = from_parts(&c, t, i, f, p);
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::Boxed(v));
        h as i32
    });
    reg!("dyn_to_string", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let s = obj_at(|o| display_obj(o, c.data()), c.data(), h);
        alloc_str(&mut c, &s)
    });

    // --- HashMap ------------------------------------------------------------
    reg!("map_new", |mut c: Caller<'_, Host>| -> i32 {
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::Map(vec![]));
        h as i32
    });
    macro_rules! map_put {
        ($name:expr, $kt:ty, $kf:ident) => {
            reg!($name, |mut c: Caller<'_, Host>, h: i32, k: $kt, t: i32, i: i64, f: f64, p: i32| {
                let key = $kf(&c, k);
                let v = from_parts(&c, t, i, f, p);
                obj_at_mut(|o| if let HObj::Map(xs) = o {
                    if let Some(e) = xs.iter_mut().find(|(ek, _)| ek.eq(&key)) {
                        e.1 = v;
                    } else {
                        xs.push((key, v));
                    }
                }, c.data_mut(), h);
            });
        };
    }
    fn key_f64(_: &Caller<'_, Host>, k: f64) -> HV {
        HV::Float(k)
    }
    fn key_bool(_: &Caller<'_, Host>, k: i32) -> HV {
        HV::Bool(k != 0)
    }
    map_put!("map_put_str", i32, key_str);
    map_put!("map_put_i64", i64, key_i64);
    map_put!("map_put_f64", f64, key_f64);
    map_put!("map_put_bool", i32, key_bool);
    macro_rules! map_get {
        ($name:expr, $kt:ty, $kf:ident, $ty:ty, $cvt:ident) => {
            reg!($name, |mut c: Caller<'_, Host>, h: i32, k: $kt| -> $ty {
                let key = $kf(&c, k);
                let v = obj_at(|o| match o {
                    HObj::Map(xs) => xs.iter().find(|(ek, _)| ek.eq(&key)).map(|(_, v)| v.clone()),
                    _ => None,
                }, c.data(), h);
                $cvt(&mut c, v.unwrap_or(HV::Void))
            });
        };
    }
    map_get!("map_get_str_i64", i32, key_str, i64, cvt_i64);
    map_get!("map_get_str_f64", i32, key_str, f64, cvt_f64);
    map_get!("map_get_str_bool", i32, key_str, i32, cvt_bool);
    map_get!("map_get_str_str", i32, key_str, i32, cvt_str);
    map_get!("map_get_str_obj", i32, key_str, i32, cvt_obj);
    map_get!("map_get_i64_i64", i64, key_i64, i64, cvt_i64);
    map_get!("map_get_i64_f64", i64, key_i64, f64, cvt_f64);
    map_get!("map_get_i64_bool", i64, key_i64, i32, cvt_bool);
    map_get!("map_get_i64_str", i64, key_i64, i32, cvt_str);
    map_get!("map_get_i64_obj", i64, key_i64, i32, cvt_obj);
    map_get!("map_get_f64_i64", f64, key_f64, i64, cvt_i64);
    map_get!("map_get_f64_f64", f64, key_f64, f64, cvt_f64);
    map_get!("map_get_f64_bool", f64, key_f64, i32, cvt_bool);
    map_get!("map_get_f64_str", f64, key_f64, i32, cvt_str);
    map_get!("map_get_f64_obj", f64, key_f64, i32, cvt_obj);
    map_get!("map_get_bool_i64", i32, key_bool, i64, cvt_i64);
    map_get!("map_get_bool_f64", i32, key_bool, f64, cvt_f64);
    map_get!("map_get_bool_bool", i32, key_bool, i32, cvt_bool);
    map_get!("map_get_bool_str", i32, key_bool, i32, cvt_str);
    map_get!("map_get_bool_obj", i32, key_bool, i32, cvt_obj);
    macro_rules! map_get_or_default {
        ($name:expr, $kt:ty, $kf:ident, $ty:ty, $cvt:ident) => {
            reg!($name, |mut c: Caller<'_, Host>, h: i32, k: $kt, t: i32, i: i64, f: f64, p: i32| -> $ty {
                let key = $kf(&c, k);
                let default = from_parts(&c, t, i, f, p);
                let v = obj_at(|o| match o {
                    HObj::Map(xs) => xs.iter().find(|(ek, _)| ek.eq(&key)).map(|(_, v)| v.clone()),
                    _ => None,
                }, c.data(), h).unwrap_or(default);
                $cvt(&mut c, v)
            });
        };
    }
    map_get_or_default!("map_get_or_default_str_i64", i32, key_str, i64, cvt_i64);
    map_get_or_default!("map_get_or_default_str_f64", i32, key_str, f64, cvt_f64);
    map_get_or_default!("map_get_or_default_str_bool", i32, key_str, i32, cvt_bool);
    map_get_or_default!("map_get_or_default_str_str", i32, key_str, i32, cvt_str);
    map_get_or_default!("map_get_or_default_str_obj", i32, key_str, i32, cvt_obj);
    map_get_or_default!("map_get_or_default_i64_i64", i64, key_i64, i64, cvt_i64);
    map_get_or_default!("map_get_or_default_i64_f64", i64, key_i64, f64, cvt_f64);
    map_get_or_default!("map_get_or_default_i64_bool", i64, key_i64, i32, cvt_bool);
    map_get_or_default!("map_get_or_default_i64_str", i64, key_i64, i32, cvt_str);
    map_get_or_default!("map_get_or_default_i64_obj", i64, key_i64, i32, cvt_obj);
    map_get_or_default!("map_get_or_default_f64_i64", f64, key_f64, i64, cvt_i64);
    map_get_or_default!("map_get_or_default_f64_f64", f64, key_f64, f64, cvt_f64);
    map_get_or_default!("map_get_or_default_f64_bool", f64, key_f64, i32, cvt_bool);
    map_get_or_default!("map_get_or_default_f64_str", f64, key_f64, i32, cvt_str);
    map_get_or_default!("map_get_or_default_f64_obj", f64, key_f64, i32, cvt_obj);
    map_get_or_default!("map_get_or_default_bool_i64", i32, key_bool, i64, cvt_i64);
    map_get_or_default!("map_get_or_default_bool_f64", i32, key_bool, f64, cvt_f64);
    map_get_or_default!("map_get_or_default_bool_bool", i32, key_bool, i32, cvt_bool);
    map_get_or_default!("map_get_or_default_bool_str", i32, key_bool, i32, cvt_str);
    map_get_or_default!("map_get_or_default_bool_obj", i32, key_bool, i32, cvt_obj);
    reg!("map_size", |c: Caller<'_, Host>, h: i32| -> i64 {
        obj_at(|o| match o { HObj::Map(xs) => xs.len() as i64, _ => 0 }, c.data(), h)
    });
    macro_rules! map_contains {
        ($name:expr, $kt:ty, $kf:ident) => {
            reg!($name, |c: Caller<'_, Host>, h: i32, k: $kt| -> i32 {
                let key = $kf(&c, k);
                obj_at(|o| match o {
                    HObj::Map(xs) => xs.iter().any(|(ek, _)| ek.eq(&key)) as i32,
                    _ => 0,
                }, c.data(), h)
            });
        };
    }
    map_contains!("map_contains_str", i32, key_str);
    map_contains!("map_contains_i64", i64, key_i64);
    map_contains!("map_contains_f64", f64, key_f64);
    map_contains!("map_contains_bool", i32, key_bool);
    reg!("map_display", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let s = obj_at(|o| display_obj(o, c.data()), c.data(), h);
        alloc_str(&mut c, &s)
    });
    reg!("map_keys", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let keys: Vec<HV> = obj_at(
            |o| match o { HObj::Map(xs) => xs.iter().map(|(k, _)| k.clone()).collect(), _ => vec![] },
            c.data(), h,
        );
        let nh = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::List(keys));
        nh as i32
    });
    reg!("map_values", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let vals: Vec<HV> = obj_at(
            |o| match o { HObj::Map(xs) => xs.iter().map(|(_, v)| v.clone()).collect(), _ => vec![] },
            c.data(), h,
        );
        let nh = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::List(vals));
        nh as i32
    });
    reg!("map_entries", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let pairs: Vec<(HV, HV)> = obj_at(
            |o| match o { HObj::Map(xs) => xs.clone(), _ => vec![] },
            c.data(), h,
        );
        let mut tuples: Vec<HV> = Vec::with_capacity(pairs.len());
        for (k, v) in pairs {
            let idx = c.data().objects.len();
            c.data_mut().objects.push(HObj::Tuple(vec![k, v]));
            tuples.push(HV::Obj(idx));
        }
        let lidx = c.data().objects.len();
        c.data_mut().objects.push(HObj::List(tuples));
        (lidx + 1) as i32
    });
    macro_rules! map_contains_value_v {
        ($name:expr, $mk:expr) => {
            reg!($name, |c: Caller<'_, Host>, h: i32, _t: i32, i: i64, f: f64, p: i32| -> i32 {
                let target = $mk(i, f, &read_str(&c, p), p);
                obj_at(|o| match o {
                    HObj::Map(xs) => xs.iter().any(|(_, x)| x.eq(&target)) as i32,
                    _ => 0,
                }, c.data(), h)
            });
        };
    }
    map_contains_value_v!("map_contains_value_i64", |i, _, _, _| HV::Int(i));
    map_contains_value_v!("map_contains_value_f64", |_, f, _, _| HV::Float(f));
    map_contains_value_v!("map_contains_value_bool", |i, _, _, _| HV::Bool(i != 0));
    map_contains_value_v!("map_contains_value_str", |_, _, s: &String, _| HV::Str(s.clone()));
    map_contains_value_v!("map_contains_value_obj", |_, _, _, p: i32| HV::Obj((p - 1) as usize));
    reg!("map_clear", |mut c: Caller<'_, Host>, h: i32| {
        obj_at_mut(|o| if let HObj::Map(xs) = o { xs.clear() }, c.data_mut(), h);
    });
    reg!("map_remove_str", |mut c: Caller<'_, Host>, h: i32, k: i32| {
        let key = HV::Str(read_str(&c, k));
        obj_at_mut(|o| if let HObj::Map(xs) = o { xs.retain(|(ek, _)| !ek.eq(&key)) }, c.data_mut(), h);
    });
    reg!("map_remove_i64", |mut c: Caller<'_, Host>, h: i32, k: i64| {
        let key = HV::Int(k);
        obj_at_mut(|o| if let HObj::Map(xs) = o { xs.retain(|(ek, _)| !ek.eq(&key)) }, c.data_mut(), h);
    });
    reg!("map_remove_f64", |mut c: Caller<'_, Host>, h: i32, k: f64| {
        let key = HV::Float(k);
        obj_at_mut(|o| if let HObj::Map(xs) = o { xs.retain(|(ek, _)| !ek.eq(&key)) }, c.data_mut(), h);
    });
    reg!("map_remove_bool", |mut c: Caller<'_, Host>, h: i32, k: i32| {
        let key = HV::Bool(k != 0);
        obj_at_mut(|o| if let HObj::Map(xs) = o { xs.retain(|(ek, _)| !ek.eq(&key)) }, c.data_mut(), h);
    });
    reg!("map_clone", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let entries: Vec<(HV, HV)> = obj_at(
            |o| match o { HObj::Map(xs) => xs.clone(), _ => vec![] },
            c.data(), h,
        );
        let nh = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::Map(entries));
        nh as i32
    });

    // --- enums --------------------------------------------------------------
    reg!("enum_new", |mut c: Caller<'_, Host>, np: i32, vp: i32, n: i64| -> i32 {
        let ename = read_str(&c, np);
        let variant = read_str(&c, vp);
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::Enum {
            ename,
            variant,
            fields: vec![HV::Void; n as usize],
        });
        h as i32
    });
    reg!("enum_set", |mut c: Caller<'_, Host>, h: i32, idx: i64, t: i32, i: i64, f: f64, p: i32| {
        let v = from_parts(&c, t, i, f, p);
        obj_at_mut(|o| if let HObj::Enum { fields, .. } = o {
            let k = idx as usize;
            if k < fields.len() { fields[k] = v; }
        }, c.data_mut(), h);
    });
    reg!("enum_variant", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let v = obj_at(|o| match o { HObj::Enum { variant, .. } => variant.clone(), _ => String::new() }, c.data(), h);
        alloc_str(&mut c, &v)
    });
    reg!("enum_display", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let s = obj_at(|o| display_obj(o, c.data()), c.data(), h);
        alloc_str(&mut c, &s)
    });

    // --- Result -------------------------------------------------------------
    reg!("result_new", |mut c: Caller<'_, Host>, ok: i32, t: i32, i: i64, f: f64, p: i32| -> i32 {
        let v = from_parts(&c, t, i, f, p);
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::Result { ok: ok != 0, val: v });
        h as i32
    });
    reg!("result_is_ok", |c: Caller<'_, Host>, h: i32| -> i32 {
        obj_at(|o| match o { HObj::Result { ok, .. } => *ok as i32, _ => 0 }, c.data(), h)
    });
    macro_rules! result_unwrap {
        ($name:expr, $ty:ty, $cvt:ident) => {
            reg!($name, |mut c: Caller<'_, Host>, h: i32| -> $ty {
                let v = obj_at(|o| match o {
                    HObj::Result { val, .. } => Some(val.clone()),
                    _ => None,
                }, c.data(), h);
                $cvt(&mut c, v.unwrap_or(HV::Void))
            });
        };
    }
    result_unwrap!("result_unwrap_i64", i64, cvt_i64);
    result_unwrap!("result_unwrap_f64", f64, cvt_f64);
    result_unwrap!("result_unwrap_bool", i32, cvt_bool);
    result_unwrap!("result_unwrap_str", i32, cvt_str);
    result_unwrap!("result_unwrap_obj", i32, cvt_obj);
    reg!("result_display", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let s = obj_at(|o| display_obj(o, c.data()), c.data(), h);
        alloc_str(&mut c, &s)
    });

    // --- tuples -------------------------------------------------------------
    reg!("tuple_new", |mut c: Caller<'_, Host>, n: i64| -> i32 {
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::Tuple(vec![HV::Void; n as usize]));
        h as i32
    });
    reg!("tuple_set", |mut c: Caller<'_, Host>, h: i32, idx: i64, t: i32, i: i64, f: f64, p: i32| {
        let v = from_parts(&c, t, i, f, p);
        obj_at_mut(|o| if let HObj::Tuple(xs) = o {
            let k = idx as usize;
            if k < xs.len() { xs[k] = v; }
        }, c.data_mut(), h);
    });
    reg!("tuple_display", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let s = obj_at(|o| display_obj(o, c.data()), c.data(), h);
        alloc_str(&mut c, &s)
    });

    // --- closures -----------------------------------------------------------
    reg!("closure_new", |mut c: Caller<'_, Host>, code: i64| -> i32 {
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::Class {
            name: "ClosureEnv".to_string(),
            fields: HashMap::new(),
            order: vec![],
        });
        class_field_mut(c.data_mut(), h as i32, "__code").insert("__code".to_string(), HV::Closure(code as u32));
        h as i32
    });

    // --- error handling -----------------------------------------------------
    reg!("err_set", |mut c: Caller<'_, Host>, t: i32, i: i64, f: f64, p: i32| {
        let v = from_parts(&c, t, i, f, p);
        c.data_mut().error = Some(v);
    });
    macro_rules! err_get {
        ($name:expr, $ty:ty, $cvt:ident) => {
            reg!($name, |mut c: Caller<'_, Host>| -> $ty {
                let v = c.data().error.clone().unwrap_or(HV::Void);
                $cvt(&mut c, v)
            });
        };
    }
    err_get!("err_get_i64", i64, cvt_i64);
    err_get!("err_get_f64", f64, cvt_f64);
    err_get!("err_get_bool", i32, cvt_bool);
    err_get!("err_get_str", i32, cvt_str);
    err_get!("err_get_obj", i32, cvt_obj);
    reg!("err_flag", |c: Caller<'_, Host>| -> i32 {
        c.data().error.is_some() as i32
    });
    reg!("err_clear", |mut c: Caller<'_, Host>| {
        c.data_mut().error = None;
    });

    // --- checked integer division -------------------------------------------
    // Wrapping semantics match the VM (INT_MIN / -1 wraps, INT_MIN % -1 is 0);
    // a zero divisor stores the VM's message and raises `div_flag`.
    macro_rules! div_rem {
        ($name:expr, $ty:ty, $msg:expr, $method:ident) => {
            reg!($name, |mut c: Caller<'_, Host>, a: i64, b: i64| -> i64 {
                let (a, b) = (a as $ty, b as $ty);
                if b == 0 {
                    c.data_mut().div_error = true;
                    c.data_mut().error = Some(HV::Str($msg.to_string()));
                    0
                } else {
                    c.data_mut().div_error = false;
                    a.$method(b) as i64
                }
            });
        };
    }
    div_rem!("int_div", i32, "Division by zero (int)", wrapping_div);
    div_rem!("int_rem", i32, "Remainder division by zero (int)", wrapping_rem);
    div_rem!("long_div", i64, "Division by zero (long)", wrapping_div);
    div_rem!("long_rem", i64, "Remainder division by zero (long)", wrapping_rem);
    reg!("div_flag", |c: Caller<'_, Host>| -> i32 {
        c.data().div_error as i32
    });

    // --- file ---------------------------------------------------------------
    reg!("file_read", |mut c: Caller<'_, Host>, p: i32| -> i32 {
        let path = file_path(&c, p);
        let s = std::fs::read_to_string(path).unwrap_or_default();
        alloc_str(&mut c, &s)
    });
    reg!("file_write", |c: Caller<'_, Host>, p: i32, data: i32| {
        let path = file_path(&c, p);
        let s = read_str(&c, data);
        std::fs::write(path, s).unwrap();
    });
    reg!("file_append", |c: Caller<'_, Host>, p: i32, data: i32| {
        use std::io::Write;
        let path = file_path(&c, p);
        let s = read_str(&c, data);
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(path).unwrap();
        f.write_all(s.as_bytes()).unwrap();
    });
    reg!("file_exists", |c: Caller<'_, Host>, p: i32| -> i32 {
        file_path(&c, p).exists() as i32
    });
    reg!("file_delete", |c: Caller<'_, Host>, p: i32| {
        std::fs::remove_file(file_path(&c, p)).unwrap();
    });
    reg!("file_size", |c: Caller<'_, Host>, p: i32| -> i64 {
        std::fs::metadata(file_path(&c, p)).map(|m| m.len() as i64).unwrap_or(0)
    });
    reg!("file_read_lines", |mut c: Caller<'_, Host>, p: i32| -> i32 {
        let lines: Vec<HV> = std::fs::read_to_string(file_path(&c, p))
            .map(|s| s.lines().map(|l| HV::Str(l.to_string())).collect())
            .unwrap_or_default();
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::List(lines));
        h as i32
    });
    reg!("file_copy", |c: Caller<'_, Host>, a: i32, b: i32| {
        let _ = std::fs::copy(file_path(&c, a), file_path(&c, b));
    });
    reg!("file_rename", |c: Caller<'_, Host>, a: i32, b: i32| -> i32 {
        std::fs::rename(file_path(&c, a), file_path(&c, b)).is_ok() as i32
    });

    // --- JSON ---------------------------------------------------------------
    reg!("json_parse", |mut c: Caller<'_, Host>, p: i32| -> i32 {
        let text = read_str(&c, p);
        match parse_json_value(&text) {
            Some(v) => jv_into_host(v, c.data_mut()),
            None => {
                let h = c.data().objects.len() + 1;
                c.data_mut().objects.push(HObj::Null);
                h as i32
            }
        }
    });
    reg!("json_stringify_i64", |mut c: Caller<'_, Host>, v: i64| -> i32 {
        alloc_str(&mut c, &v.to_string())
    });
    reg!("json_stringify_f64", |mut c: Caller<'_, Host>, v: f64| -> i32 {
        alloc_str(&mut c, &v.to_string())
    });
    reg!("json_stringify_bool", |mut c: Caller<'_, Host>, v: i32| -> i32 {
        alloc_str(&mut c, if v != 0 { "true" } else { "false" })
    });
    reg!("json_stringify_str", |mut c: Caller<'_, Host>, p: i32| -> i32 {
        let s = json_quote(&read_str(&c, p));
        alloc_str(&mut c, &s)
    });
    reg!("json_stringify_handle", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let s = json_ser_obj(&c.data().objects[(h - 1) as usize], c.data());
        alloc_str(&mut c, &s)
    });

    // --- object display (io::println of handles) ----------------------------
    reg!("obj_display_named", |mut c: Caller<'_, Host>, h: i32, np: i32| -> i32 {
        let name = read_str(&c, np);
        let s = display_named_obj(&c.data().objects[(h - 1) as usize], &name, c.data());
        alloc_str(&mut c, &s)
    });

    // --- regex --------------------------------------------------------------
    reg!("regex_match", |c: Caller<'_, Host>, pp: i32, ip: i32| -> i32 {
        let pattern = read_str(&c, pp);
        let input = read_str(&c, ip);
        let re = regex::Regex::new(&pattern).expect("invalid regex pattern");
        re.is_match(&input) as i32
    });
    reg!("regex_find", |mut c: Caller<'_, Host>, pp: i32, ip: i32| -> i32 {
        let pattern = read_str(&c, pp);
        let input = read_str(&c, ip);
        let re = regex::Regex::new(&pattern).expect("invalid regex pattern");
        let s = match re.find(&input) {
            Some(m) => format!(
                "{},{},{}",
                input[..m.start()].chars().count(),
                input[..m.end()].chars().count(),
                m.as_str()
            ),
            None => String::new(),
        };
        alloc_str(&mut c, &s)
    });
    reg!("regex_replace", |mut c: Caller<'_, Host>, pp: i32, ip: i32, rp: i32| -> i32 {
        let pattern = read_str(&c, pp);
        let input = read_str(&c, ip);
        let replacement = read_str(&c, rp);
        let re = regex::Regex::new(&pattern).expect("invalid regex pattern");
        let s = re.replace_all(&input, &replacement).to_string();
        alloc_str(&mut c, &s)
    });
    reg!("regex_group_count", |c: Caller<'_, Host>, pp: i32| -> i64 {
        let re = regex::Regex::new(&read_str(&c, pp)).expect("invalid regex pattern");
        (re.captures_len() as i64) - 1
    });
    reg!("regex_find_groups", |mut c: Caller<'_, Host>, pp: i32, ip: i32| -> i32 {
        let pattern = read_str(&c, pp);
        let input = read_str(&c, ip);
        let re = regex::Regex::new(&pattern).expect("invalid regex pattern");
        let s = match re.captures(&input) {
            Some(caps) => caps.iter().map(|m| match m {
                Some(m) => format!(
                    "{},{},{}",
                    input[..m.start()].chars().count(),
                    input[..m.end()].chars().count(),
                    m.as_str().replace('\\', "\\\\").replace(';', "\\s")
                ),
                None => "-1,-1,".to_string(),
            }).collect::<Vec<_>>().join(";"),
            None => String::new(),
        };
        alloc_str(&mut c, &s)
    });
    reg!("regex_sub_n", |mut c: Caller<'_, Host>, pp: i32, rp: i32, ip: i32, n: i64| -> i32 {
        let pattern = read_str(&c, pp);
        let input = read_str(&c, ip);
        let replacement = read_str(&c, rp);
        let re = regex::Regex::new(&pattern).expect("invalid regex pattern");
        let mut count = 0i64;
        let s = re.replace_all(&input, |caps: &regex::Captures| {
            if count < n {
                count += 1;
                let mut expanded = String::new();
                caps.expand(&replacement, &mut expanded);
                expanded
            } else {
                caps[0].to_string()
            }
        }).to_string();
        alloc_str(&mut c, &s)
    });
    reg!("regex_full_match", |c: Caller<'_, Host>, pp: i32, ip: i32| -> i32 {
        let pattern = read_str(&c, pp);
        let input = read_str(&c, ip);
        let re = regex::Regex::new(&format!("^(?:{})$", pattern)).expect("invalid regex pattern");
        re.is_match(&input) as i32
    });
    reg!("regex_split", |mut c: Caller<'_, Host>, pp: i32, ip: i32| -> i32 {
        let pattern = read_str(&c, pp);
        let input = read_str(&c, ip);
        let re = regex::Regex::new(&pattern).expect("invalid regex pattern");
        let parts: Vec<HV> = re.split(&input).map(|s| HV::Str(s.to_string())).collect();
        let h = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::List(parts));
        h as i32
    });
    reg!("regex_find_with_flags", |mut c: Caller<'_, Host>, pp: i32, ip: i32, fp: i32| -> i32 {
        let pattern = read_str(&c, pp);
        let input = read_str(&c, ip);
        let flags = read_str(&c, fp);
        let full = if flags.is_empty() { pattern } else { format!("(?{}){}", flags, pattern) };
        let re = regex::Regex::new(&full).expect("invalid regex pattern");
        let s = match re.find(&input) {
            Some(m) => format!(
                "{},{},{}",
                input[..m.start()].chars().count(),
                input[..m.end()].chars().count(),
                m.as_str()
            ),
            None => String::new(),
        };
        alloc_str(&mut c, &s)
    });
    reg!("regex_match_with_flags", |c: Caller<'_, Host>, pp: i32, ip: i32, fp: i32| -> i32 {
        let pattern = read_str(&c, pp);
        let input = read_str(&c, ip);
        let flags = read_str(&c, fp);
        let full = if flags.is_empty() { pattern } else { format!("(?{}){}", flags, pattern) };
        regex::Regex::new(&full)
            .expect("invalid regex pattern")
            .is_match(&input) as i32
    });
    reg!("regex_find_named_capture", |mut c: Caller<'_, Host>, pp: i32, ip: i32, gp: i32| -> i32 {
        let pattern = read_str(&c, pp);
        let input = read_str(&c, ip);
        let group = read_str(&c, gp);
        let re = regex::Regex::new(&pattern).expect("invalid regex pattern");
        let s = re
            .captures(&input)
            .and_then(|caps| caps.name(&group).map(|m| m.as_str().to_string()))
            .unwrap_or_default();
        alloc_str(&mut c, &s)
    });
    reg!("regex_find_all_named_captures", |mut c: Caller<'_, Host>, pp: i32, ip: i32| -> i32 {
        let pattern = read_str(&c, pp);
        let input = read_str(&c, ip);
        let re = regex::Regex::new(&pattern).expect("invalid regex pattern");
        let s = match re.captures(&input) {
            Some(caps) => {
                let mut parts: Vec<String> = Vec::new();
                for (idx, opt_name) in re.capture_names().enumerate() {
                    if idx == 0 {
                        continue;
                    }
                    if let Some(name) = opt_name {
                        if let Some(m) = caps.get(idx) {
                            parts.push(format!("{}={}", name, m.as_str()));
                        }
                    }
                }
                parts.join(";")
            }
            None => String::new(),
        };
        alloc_str(&mut c, &s)
    });

    // --- OS read-only queries ------------------------------------------------
    reg!("os_name", |mut c: Caller<'_, Host>| -> i32 {
        alloc_str(&mut c, std::env::consts::OS)
    });
    reg!("os_arch", |mut c: Caller<'_, Host>| -> i32 {
        alloc_str(&mut c, std::env::consts::ARCH)
    });
    reg!("os_family", |mut c: Caller<'_, Host>| -> i32 {
        alloc_str(&mut c, std::env::consts::FAMILY)
    });
    reg!("os_cpu_count", |_: Caller<'_, Host>| -> i64 {
        // Ask the VM native itself so host and bytecode cannot disagree when
        // the process affinity or container quota changes between calls.
        trc::bytecode::vm::natives::lookup_builtin_native("Os_cpuCount")
            .and_then(|f| f(&[]).ok())
            .and_then(|v| v.to_i64())
            .unwrap_or(1)
    });
    reg!("os_getcwd", |mut c: Caller<'_, Host>| -> i32 {
        let s = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        alloc_str(&mut c, &s)
    });
    reg!("os_getenv", |mut c: Caller<'_, Host>, np: i32| -> i32 {
        let s = std::env::var(read_str(&c, np)).unwrap_or_else(|_| "null".to_string());
        alloc_str(&mut c, &s)
    });
    reg!("os_user_name", |mut c: Caller<'_, Host>| -> i32 {
        let s = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
        alloc_str(&mut c, &s)
    });
    reg!("os_host_name", |mut c: Caller<'_, Host>| -> i32 {
        let s = std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")).unwrap_or_default();
        alloc_str(&mut c, &s)
    });
    reg!("os_urandom", |mut c: Caller<'_, Host>, n: i64| -> i32 {
        // Deterministic emulation: fixed zero bytes; only the length is observable
        // in parity tests because the VM's OS entropy is nondeterministic.
        let s = "00".repeat(n.max(0) as usize);
        alloc_str(&mut c, &s)
    });
    reg!("os_chmod", |mut c: Caller<'_, Host>, pp: i32, m: i32| -> i32 {
        let _ = (m, file_path(&c, pp));
        let h = c.data().objects.len() + 1;
        let msg = if cfg!(unix) { "" } else { "Os_chmod: not supported on this platform" };
        c.data_mut().objects.push(HObj::Result {
            ok: cfg!(unix),
            val: HV::Str(msg.to_string()),
        });
        h as i32
    });
    reg!("os_makedirs", |c: Caller<'_, Host>, pp: i32| {
        let _ = std::fs::create_dir_all(file_path(&c, pp));
    });
    reg!("os_getpid", |_: Caller<'_, Host>| -> i64 {
        std::process::id() as i64
    });
    // --- networking (deterministic host emulation) --------------------------
    reg!("socket_new", |mut c: Caller<'_, Host>| -> i64 {
        let h = c.data().next_socket;
        c.data_mut().next_socket += 1;
        h
    });
    reg!("socket_connect", |mut c: Caller<'_, Host>, h: i64, hp: i32, port: i64| {
        let host = read_str(&c, hp);
        let stream = TcpStream::connect(format!("{}:{}", host, port))
            .expect("wasm host: loopback socket fixture must accept connections");
        c.data_mut().sockets.insert(h, stream);
    });
    reg!("socket_send", |mut c: Caller<'_, Host>, h: i64, dp: i32| -> i64 {
        let data = read_str(&c, dp);
        let stream = c.data_mut().sockets.get_mut(&h)
            .expect("wasm host: socket_send on unknown handle");
        stream.write(data.as_bytes()).unwrap_or(0) as i64
    });
    reg!("socket_recv", |mut c: Caller<'_, Host>, h: i64, max: i64| -> i32 {
        let mut buf = vec![0u8; max.max(0) as usize];
        let n = {
            let stream = c.data_mut().sockets.get_mut(&h)
                .expect("wasm host: socket_recv on unknown handle");
            stream.read(&mut buf).unwrap_or(0)
        };
        alloc_str(&mut c, &String::from_utf8_lossy(&buf[..n]))
    });
    reg!("socket_close", |mut c: Caller<'_, Host>, h: i64| {
        c.data_mut().sockets.remove(&h);
    });
    reg!("socket_set_timeout", |mut c: Caller<'_, Host>, h: i64, ms: i64| {
        if let Some(stream) = c.data_mut().sockets.get_mut(&h) {
            let d = Duration::from_millis(ms.max(0) as u64);
            let _ = stream.set_read_timeout(Some(d));
            let _ = stream.set_write_timeout(Some(d));
        }
    });
    reg!("net_connect", |mut c: Caller<'_, Host>, hp: i32, port: i64| -> i64 {
        let host = read_str(&c, hp);
        let h = c.data().next_net;
        c.data_mut().next_net += 1;
        if let Ok(stream) = TcpStream::connect(format!("{}:{}", host, port)) {
            c.data_mut().net_sockets.insert(h, stream);
        }
        h
    });
    reg!("net_send", |mut c: Caller<'_, Host>, h: i64, dp: i32| -> i64 {
        let data = read_str(&c, dp);
        match c.data_mut().net_sockets.get_mut(&h) {
            Some(stream) => stream.write(data.as_bytes()).unwrap_or(0) as i64,
            None => 0,
        }
    });
    reg!("net_receive", |mut c: Caller<'_, Host>, h: i64, max: i64| -> i32 {
        let mut buf = vec![0u8; max.max(0) as usize];
        let n = match c.data_mut().net_sockets.get_mut(&h) {
            Some(stream) => stream.read(&mut buf).unwrap_or(0),
            None => 0,
        };
        alloc_str(&mut c, &String::from_utf8_lossy(&buf[..n]))
    });
    reg!("net_close", |mut c: Caller<'_, Host>, h: i64| {
        c.data_mut().net_sockets.remove(&h);
    });
    reg!("net_set_timeout", |c: Caller<'_, Host>, h: i64, ms: i64| {
        if let Some(stream) = c.data().net_sockets.get(&h) {
            let d = Duration::from_millis(ms.max(0) as u64);
            let _ = stream.set_read_timeout(Some(d));
            let _ = stream.set_write_timeout(Some(d));
        }
    });
    reg!("net_get_local_address", |_: Caller<'_, Host>, _h: i64| -> i32 {
        // The VM returns "" for the non-Socket integer handle TcpClient stores.
        0
    });
    reg!("net_get_remote_address", |_: Caller<'_, Host>, _h: i64| -> i32 {
        0
    });
    reg!("udp_socket_new", |mut c: Caller<'_, Host>| -> i64 {
        let h = c.data().next_udp;
        c.data_mut().next_udp += 1;
        h
    });
    reg!("udp_socket_close", |_: Caller<'_, Host>, _h: i64| {});
    reg!("udp_socket_set_timeout", |_: Caller<'_, Host>, _h: i64, _ms: i64| {});
    // The VM native returns the same fixture body for this URL without I/O.
    reg!("http_get", |mut c: Caller<'_, Host>, up: i32| -> i32 {
        let url = read_str(&c, up);
        let body = http_fixture_body(&url, "GET");
        alloc_str(&mut c, &body)
    });
    reg!("http_post", |mut c: Caller<'_, Host>, up: i32, _bp: i32, _cp: i32| -> i32 {
        let url = read_str(&c, up);
        let body = http_fixture_body(&url, "POST");
        alloc_str(&mut c, &body)
    });
    reg!("http_put", |mut c: Caller<'_, Host>, up: i32, _bp: i32, _cp: i32| -> i32 {
        let url = read_str(&c, up);
        let body = http_fixture_body(&url, "PUT");
        alloc_str(&mut c, &body)
    });
    reg!("http_delete", |mut c: Caller<'_, Host>, up: i32| -> i32 {
        let url = read_str(&c, up);
        let body = http_fixture_body(&url, "DELETE");
        alloc_str(&mut c, &body)
    });
    reg!("http_patch", |mut c: Caller<'_, Host>, up: i32, _bp: i32, _cp: i32| -> i32 {
        let url = read_str(&c, up);
        let body = http_fixture_body(&url, "PATCH");
        alloc_str(&mut c, &body)
    });
    reg!("http_head", |mut c: Caller<'_, Host>, up: i32| -> i32 {
        let url = read_str(&c, up);
        let body = http_fixture_body(&url, "HEAD");
        alloc_str(&mut c, &body)
    });
    reg!("http_set_timeout", |_: Caller<'_, Host>, _ms: i64| {});
    reg!("http_set_follow_redirects", |_: Caller<'_, Host>, _flag: i64| {});

    // --- iterators ----------------------------------------------------------
    reg!("iterator_new", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let elems: Vec<HV> = obj_at(
            |o| match o { HObj::List(xs) => xs.clone(), _ => vec![] },
            c.data(), h,
        );
        let lh = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::List(elems));
        let ih = c.data().objects.len() + 1;
        let mut fields = HashMap::new();
        fields.insert("_elements".to_string(), HV::Obj(lh - 1));
        fields.insert("_index".to_string(), HV::Int(0));
        c.data_mut().objects.push(HObj::Class {
            name: "Iterator".to_string(),
            fields,
            order: vec!["_elements".to_string(), "_index".to_string()],
        });
        ih as i32
    });
    reg!("iterator_from_list", |mut c: Caller<'_, Host>, lh: i32| -> i32 {
        obj_at(
            |o| match o { HObj::List(xs) => xs.clone(), _ => vec![] },
            c.data(), lh,
        );
        let ih = c.data().objects.len() + 1;
        let mut fields = HashMap::new();
        fields.insert("_elements".to_string(), HV::Obj(lh as usize - 1));
        fields.insert("_index".to_string(), HV::Int(0));
        c.data_mut().objects.push(HObj::Class {
            name: "Iterator".to_string(),
            fields,
            order: vec!["_elements".to_string(), "_index".to_string()],
        });
        ih as i32
    });
    reg!("iterator_collect", |mut c: Caller<'_, Host>, h: i32| -> i32 {
        let idx = match class_field(c.data(), h, "_index") { HV::Int(v) => v as usize, _ => 0 };
        let src = match class_field(c.data(), h, "_elements") { HV::Obj(v) => (v + 1) as i32, _ => 0 };
        let remaining: Vec<HV> = obj_at(
            |o| match o { HObj::List(xs) => xs.iter().skip(idx).cloned().collect(), _ => vec![] },
            c.data(), src,
        );
        let nh = c.data().objects.len() + 1;
        c.data_mut().objects.push(HObj::List(remaining));
        nh as i32
    });
    reg!("iterator_sum", |c: Caller<'_, Host>, h: i32| -> f64 {
        let mut total = 0.0;
        for v in iterator_remaining(c.data(), h) {
            total += hv_num(&v);
        }
        total
    });
    reg!("iterator_product", |c: Caller<'_, Host>, h: i32| -> f64 {
        let mut result = 1.0;
        for v in iterator_remaining(c.data(), h) {
            result *= hv_num(&v);
        }
        result
    });
}

/// Elements left in an iterator (from `_index` to the end of `_elements`).
fn iterator_remaining(host: &Host, h: i32) -> Vec<HV> {
    let idx = match class_field(host, h, "_index") { HV::Int(v) => v as usize, _ => 0 };
    match class_field(host, h, "_elements") {
        HV::Obj(o) => match host.objects.get(o) {
            Some(HObj::List(xs)) => xs.iter().skip(idx).cloned().collect(),
            _ => vec![],
        },
        _ => vec![],
    }
}

fn display_named_obj(obj: &HObj, name: &str, host: &Host) -> String {
    match obj {
        HObj::List(elems) => {
            let items: Vec<String> = elems.iter().map(|e| e.display(host)).collect();
            format!("{}(_elements: [{}])", name, items.join(", "))
        }
        HObj::Map(entries) => {
            let values: Vec<String> = entries.iter().map(|(_, v)| v.display(host)).collect();
            let keys: Vec<String> = entries.iter().map(|(k, _)| k.display(host)).collect();
            // The VM sorts class field names, so `_keys` precedes `_values`.
            format!(
                "{}(_keys: [{}], _values: [{}])",
                name,
                keys.join(", "),
                values.join(", ")
            )
        }
        other => display_obj(other, host),
    }
}

/// Minimal recursive-descent JSON parser used by the `json_parse` host import.
/// Produces the same host object shapes the bytecode VM uses for parsed JSON.
fn parse_json_value_old(text: &str) -> Option<HObj> {
    struct P<'a> {
        b: &'a [u8],
        i: usize,
    }
    impl<'a> P<'a> {
        fn ws(&mut self) {
            while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
        }
        fn val(&mut self) -> Option<HV> {
            self.ws();
            match *self.b.get(self.i)? {
                b'n' => {
                    self.i += 4;
                    Some(HV::Void)
                }
                b't' => {
                    self.i += 4;
                    Some(HV::Bool(true))
                }
                b'f' => {
                    self.i += 5;
                    Some(HV::Bool(false))
                }
                b'"' => self.string().map(HV::Str),
                b'[' => {
                    self.i += 1;
                    let mut xs = Vec::new();
                    self.ws();
                    if self.b.get(self.i) == Some(&b']') {
                        self.i += 1;
                    } else {
                        loop {
                            xs.push(self.val()?);
                            self.ws();
                            match self.b.get(self.i) {
                                Some(b',') => self.i += 1,
                                Some(b']') => {
                                    self.i += 1;
                                    break;
                                }
                                _ => return None,
                            }
                        }
                    }
                    {
                        // Encode arrays/maps out-of-band via sentinel objects.
                        let idx = LAST_PARSED.with(|cell| {
                            let mut v = cell.borrow_mut();
                            let i = v.len();
                            v.push(None);
                            i
                        });
                        LAST_PARSED.with(|cell| {
                            cell.borrow_mut()[idx] = Some(HObj::List(xs));
                        });
                        Some(HV::Obj(idx))
                    }
                }
                b'{' => {
                    self.i += 1;
                    let mut entries = Vec::new();
                    self.ws();
                    if self.b.get(self.i) == Some(&b'}') {
                        self.i += 1;
                    } else {
                        loop {
                            self.ws();
                            let k = self.string()?;
                            self.ws();
                            if self.b.get(self.i) != Some(&b':') {
                                return None;
                            }
                            self.i += 1;
                            let v = self.val()?;
                            entries.push((HV::Str(k), v));
                            self.ws();
                            match self.b.get(self.i) {
                                Some(b',') => self.i += 1,
                                Some(b'}') => {
                                    self.i += 1;
                                    break;
                                }
                                _ => return None,
                            }
                        }
                    }
                    let idx = LAST_PARSED.with(|cell| {
                        let mut v = cell.borrow_mut();
                        let i = v.len();
                        v.push(None);
                        i
                    });
                    LAST_PARSED.with(|cell| {
                        cell.borrow_mut()[idx] = Some(HObj::Map(entries));
                    });
                    Some(HV::Obj(idx))
                }
                b'-' | b'0'..=b'9' => self.number(),
                _ => None,
            }
        }
        fn string(&mut self) -> Option<String> {
            if self.b.get(self.i) != Some(&b'"') {
                return None;
            }
            self.i += 1;
            let mut s = String::new();
            while self.i < self.b.len() {
                let c = self.b[self.i];
                self.i += 1;
                match c {
                    b'"' => return Some(s),
                    b'\\' => {
                        let e = *self.b.get(self.i)?;
                        self.i += 1;
                        s.push(match e {
                            b'n' => '\n',
                            b'r' => '\r',
                            b't' => '\t',
                            b'"' => '"',
                            b'\\' => '\\',
                            b'/' => '/',
                            _ => e as char,
                        });
                    }
                    _ => s.push(c as char),
                }
            }
            None
        }
        fn number(&mut self) -> Option<HV> {
            let start = self.i;
            let mut float = false;
            if self.b.get(self.i) == Some(&b'-') {
                self.i += 1;
            }
            while self.i < self.b.len() {
                match self.b[self.i] {
                    b'0'..=b'9' => self.i += 1,
                    b'.' | b'e' | b'E' => {
                        float = true;
                        self.i += 1;
                    }
                    _ => break,
                }
            }
            let s = std::str::from_utf8(&self.b[start..self.i]).ok()?;
            if float {
                s.parse::<f64>().ok().map(HV::Float)
            } else {
                s.parse::<i64>().ok().map(HV::Int)
            }
        }
    }
    thread_local! {
        static LAST_PARSED: std::cell::RefCell<Vec<Option<HObj>>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let mut p = P { b: text.as_bytes(), i: 0 };
    let v = p.val()?;
    p.ws();
    if p.i != p.b.len() {
        return None;
    }
    match v {
        HV::Obj(idx) => LAST_PARSED.with(|cell| cell.borrow_mut()[idx].take()),
        HV::Void => Some(HObj::Null),
        HV::Int(n) => Some(HObj::Boxed(HV::Int(n))),
        HV::Float(f) => Some(HObj::Boxed(HV::Float(f))),
        HV::Bool(b) => Some(HObj::Boxed(HV::Bool(b))),
        HV::Str(s) => Some(HObj::Boxed(HV::Str(s))),
        HV::Closure(_) => None,
    }
}

enum JV {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Array(Vec<JV>),
    Object(Vec<(String, JV)>),
}

fn jv_into_host(v: JV, host: &mut Host) -> i32 {
    let obj = match v {
        JV::Null => HObj::Null,
        JV::Bool(b) => HObj::Boxed(HV::Bool(b)),
        JV::Int(n) => HObj::Boxed(HV::Int(n)),
        JV::Float(f) => HObj::Boxed(HV::Float(f)),
        JV::Str(s) => HObj::Boxed(HV::Str(s)),
        JV::Array(xs) => {
            let elems: Vec<HV> = xs
                .into_iter()
                .map(|x| HV::Obj(jv_into_host(x, host) as usize - 1))
                .collect();
            HObj::List(elems)
        }
        JV::Object(entries) => {
            let pairs: Vec<(HV, HV)> = entries
                .into_iter()
                .map(|(k, v)| (HV::Str(k), HV::Obj(jv_into_host(v, host) as usize - 1)))
                .collect();
            HObj::Map(pairs)
        }
    };
    let h = host.objects.len() + 1;
    host.objects.push(obj);
    h as i32
}

fn parse_json_value(text: &str) -> Option<JV> {
    struct P<'a> {
        b: &'a [u8],
        i: usize,
    }
    impl<'a> P<'a> {
        fn ws(&mut self) {
            while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
        }
        fn val(&mut self) -> Option<JV> {
            self.ws();
            match *self.b.get(self.i)? {
                b'n' => {
                    self.i += 4;
                    Some(JV::Null)
                }
                b't' => {
                    self.i += 4;
                    Some(JV::Bool(true))
                }
                b'f' => {
                    self.i += 5;
                    Some(JV::Bool(false))
                }
                b'"' => self.string().map(JV::Str),
                b'[' => {
                    self.i += 1;
                    let mut xs = Vec::new();
                    self.ws();
                    if self.b.get(self.i) == Some(&b']') {
                        self.i += 1;
                    } else {
                        loop {
                            xs.push(self.val()?);
                            self.ws();
                            match self.b.get(self.i) {
                                Some(b',') => self.i += 1,
                                Some(b']') => {
                                    self.i += 1;
                                    break;
                                }
                                _ => return None,
                            }
                        }
                    }
                    Some(JV::Array(xs))
                }
                b'{' => {
                    self.i += 1;
                    let mut entries = Vec::new();
                    self.ws();
                    if self.b.get(self.i) == Some(&b'}') {
                        self.i += 1;
                    } else {
                        loop {
                            self.ws();
                            let k = self.string()?;
                            self.ws();
                            if self.b.get(self.i) != Some(&b':') {
                                return None;
                            }
                            self.i += 1;
                            let v = self.val()?;
                            entries.push((k, v));
                            self.ws();
                            match self.b.get(self.i) {
                                Some(b',') => self.i += 1,
                                Some(b'}') => {
                                    self.i += 1;
                                    break;
                                }
                                _ => return None,
                            }
                        }
                    }
                    Some(JV::Object(entries))
                }
                b'-' | b'0'..=b'9' => self.number(),
                _ => None,
            }
        }
        fn string(&mut self) -> Option<String> {
            if self.b.get(self.i) != Some(&b'"') {
                return None;
            }
            self.i += 1;
            let mut s = String::new();
            while self.i < self.b.len() {
                let c = self.b[self.i];
                self.i += 1;
                match c {
                    b'"' => return Some(s),
                    b'\\' => {
                        let e = *self.b.get(self.i)?;
                        self.i += 1;
                        s.push(match e {
                            b'n' => '\n',
                            b'r' => '\r',
                            b't' => '\t',
                            b'"' => '"',
                            b'\\' => '\\',
                            b'/' => '/',
                            _ => e as char,
                        });
                    }
                    _ => s.push(c as char),
                }
            }
            None
        }
        fn number(&mut self) -> Option<JV> {
            let start = self.i;
            let mut float = false;
            if self.b.get(self.i) == Some(&b'-') {
                self.i += 1;
            }
            while self.i < self.b.len() {
                match self.b[self.i] {
                    b'0'..=b'9' => self.i += 1,
                    b'.' | b'e' | b'E' => {
                        float = true;
                        self.i += 1;
                    }
                    _ => break,
                }
            }
            let s = std::str::from_utf8(&self.b[start..self.i]).ok()?;
            if float {
                s.parse::<f64>().ok().map(JV::Float)
            } else {
                s.parse::<i64>().ok().map(JV::Int)
            }
        }
    }
    let mut p = P { b: text.as_bytes(), i: 0 };
    let v = p.val()?;
    p.ws();
    if p.i != p.b.len() {
        return None;
    }
    Some(v)
}

pub fn typed_ast(src: &str) -> trc::ast::Program {
    let tokens = trc::lexer::tokenize(src).expect("tokenize");
    let ast = trc::parser::parse(tokens).expect("parse");
    trc::analyzer::analyze(&ast).expect("analyze")
}

pub fn compile_wasm(src: &str) -> Vec<u8> {
    let typed = typed_ast(src);
    trc::codegen::wasm::compile_to_wasm(&typed).expect("wasm codegen")
}

pub fn run_wasm(bytes: &[u8]) -> Vec<String> {
    run_wasm_with_root(bytes, Path::new(""))
}

pub fn run_wasm_with_root(bytes: &[u8], root: &Path) -> Vec<String> {
    let engine = wasmi::Engine::default();
    let host = Host {
        root: root.to_path_buf(),
        next_socket: 1,
        next_net: 1,
        next_udp: 1,
        ..Default::default()
    };
    let mut store = wasmi::Store::new(&engine, host);
    let mut linker = wasmi::Linker::new(&engine);
    register_host(&mut linker);
    let module = wasmi::Module::new(&engine, bytes).expect("valid wasm module");
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");
    let main = instance
        .get_typed_func::<(), ()>(&store, "main")
        .expect("exported main");
    main.call(&mut store, ()).expect("run main");
    store.into_data().output
}

pub fn run_vm(src: &str) -> Vec<String> {
    let typed = typed_ast(src);
    trc::bytecode::execute(&typed).expect("bytecode execution")
}

/// Run a module expected to abort, returning the trap message.
pub fn run_wasm_expect_trap(bytes: &[u8]) -> String {
    let engine = wasmi::Engine::default();
    let host = Host {
        root: PathBuf::new(),
        next_socket: 1,
        next_net: 1,
        next_udp: 1,
        ..Default::default()
    };
    let mut store = wasmi::Store::new(&engine, host);
    let mut linker = wasmi::Linker::new(&engine);
    register_host(&mut linker);
    let module = wasmi::Module::new(&engine, bytes).expect("valid wasm module");
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");
    let main = instance
        .get_typed_func::<(), ()>(&store, "main")
        .expect("exported main");
    match main.call(&mut store, ()) {
        Ok(()) => panic!("expected the WASM module to abort, but main returned"),
        Err(e) => e.to_string(),
    }
}

/// Run source on the VM expected to abort, returning the error message.
pub fn run_vm_expect_err(src: &str) -> String {
    let typed = typed_ast(src);
    trc::bytecode::execute(&typed).expect_err("expected the bytecode VM to abort")
}

pub fn assert_parity(src: &str) {
    let wasm = run_wasm(&compile_wasm(src));
    let vm = run_vm(src);
    assert_eq!(wasm, vm, "WASM output diverged from bytecode VM");
}

/// Assert WASM output where the bytecode VM rejects the source (e.g. string
/// ordering), so a VM parity assertion is not possible.
pub fn assert_wasm_output(src: &str, expected: &[&str]) {
    let got = run_wasm(&compile_wasm(src));
    assert_eq!(got, expected, "unexpected WASM output");
}

pub fn assert_parity_with_root(src: &str, root: &str) {
    let wasm = run_wasm_with_root(&compile_wasm(src), Path::new(root));
    let typed = typed_ast(src);
    let vm = trc::bytecode::execute_with_root(&typed, std::path::Path::new(root))
        .expect("bytecode execution with module root");
    assert_eq!(wasm, vm, "WASM output diverged from bytecode VM (module test)");
}

pub fn assert_compile_error(src: &str, needle: &str) {
    let typed = typed_ast(src);
    let err = trc::codegen::wasm::compile_to_wasm(&typed)
        .expect_err("expected an explicit wasm error");
    assert!(
        err.contains(needle),
        "expected error containing '{}', got '{}'",
        needle,
        err
    );
}

