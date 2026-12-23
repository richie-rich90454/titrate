// Titrate bytecode VM – runtime value type
// Precision in every step – richie-rich90454, 2026

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Native function signature
// ---------------------------------------------------------------------------

/// A native (host) function callable from the VM.
pub type NativeFn = fn(&[Value]) -> Result<Value, String>;

// ---------------------------------------------------------------------------
// Control flow signal
// ---------------------------------------------------------------------------

/// Signals used by bytecode instructions to alter control flow.
#[derive(Clone, Debug)]
pub enum ControlFlow {
    None,
    Break,
    Continue,
    Return(Value),
}

// ---------------------------------------------------------------------------
// Runtime value
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub enum Value {
    Void,
    Null,
    Moved,
    Bool(bool),
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Vast(i128),
    Uvast(u128),
    Float(f32),
    Double(f64),
    Half(f32),
    Quad(f64),
    Char(char),
    String(Rc<String>),
    ClassInstance {
        class_name: Rc<String>,
        fields: Rc<RefCell<HashMap<String, Value>>>,
        vtable: Rc<HashMap<String, Vec<u16>>>,
    },
    EnumInstance {
        enum_name: Rc<String>,
        variant: Rc<String>,
        fields: Box<Vec<Value>>,
    },
    Array {
        elements: Vec<Value>,
    },
    Tuple {
        elements: Vec<Value>,
    },
    Owned(Box<Value>),
    Ref(usize),
    RawPtr(usize),
    Function(u16),
    NativeFn(u16),
    ResultOk(Box<Value>),
    ResultErr(Box<Value>),
    EnumVariant {
        enum_name: Rc<String>,
        variant: Rc<String>,
        field_count: usize,
    },
    FileHandle(Rc<RefCell<Option<File>>>),
    Socket(Rc<RefCell<Option<std::net::TcpStream>>>),
    Listener(Rc<RefCell<Option<std::net::TcpListener>>>),
    Closure {
        func_idx: usize,
        upvalues: Box<Vec<Rc<RefCell<Value>>>>,
    },
    /// A shared cell wrapping a value. Used for closure capture: when a
    /// local variable is captured by a closure, its stack slot is replaced
    /// with a `Cell` so that mutations through `SET_UPVALUE` are visible to
    /// the enclosing scope (and vice versa). `LOAD_LOCAL`/`STORE_LOCAL`
    /// transparently dereference `Cell` values.
    Cell(Rc<RefCell<Value>>),
}

// ---------------------------------------------------------------------------
// Value methods
// ---------------------------------------------------------------------------

impl Value {
    /// Returns whether this value is considered true in a boolean context.
    /// Mirrors the old tree-walking interpreter exactly.
    pub fn is_truthy(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Byte(v) => *v != 0,
            Value::Short(v) => *v != 0,
            Value::Int(v) => *v != 0,
            Value::Long(v) => *v != 0,
            Value::Vast(v) => *v != 0,
            Value::Uvast(v) => *v != 0,
            Value::Float(v) => *v != 0.0,
            Value::Double(v) => *v != 0.0,
            Value::Half(v) => *v != 0.0,
            Value::Quad(v) => *v != 0.0,
            Value::String(s) => !s.is_empty(),
            Value::Null => false,
            Value::Void => false,
            Value::Moved => false,
            Value::Cell(rc) => rc.borrow().is_truthy(),
            _ => true,
        }
    }

    /// Attempt to convert the value to `i64`.
    pub fn to_i64(&self) -> Option<i64> {
        match self {
            Value::Byte(v) => Some(*v as i64),
            Value::Short(v) => Some(*v as i64),
            Value::Int(v) => Some(*v as i64),
            Value::Long(v) => Some(*v),
            Value::Vast(v) => Some(*v as i64),
            Value::Uvast(v) => Some(*v as i64),
            Value::Char(c) => Some(*c as i64),
            Value::Bool(b) => Some(if *b { 1 } else { 0 }),
            Value::Float(v) => Some(*v as i64),
            Value::Double(v) => Some(*v as i64),
            Value::Half(v) => Some(*v as i64),
            Value::Quad(v) => Some(*v as i64),
            Value::Null => None,
            Value::ResultOk(inner) => inner.to_i64(),
            Value::ResultErr(inner) => inner.to_i64(),
            Value::Cell(rc) => rc.borrow().to_i64(),
            Value::String(s) => {
                if let Ok(v) = s.parse::<i64>() {
                    Some(v)
                } else if let Ok(v) = s.parse::<f64>() {
                    Some(v as i64)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Attempt to convert the value to `u128`.
    pub fn to_u128(&self) -> Option<u128> {
        match self {
            Value::Byte(v) => Some(*v as u128),
            Value::Short(v) => Some(*v as u128),
            Value::Int(v) => Some(*v as u128),
            Value::Long(v) => Some(*v as u128),
            Value::Vast(v) => Some(*v as u128),
            Value::Uvast(v) => Some(*v),
            Value::Char(c) => Some(*c as u128),
            Value::Bool(b) => Some(if *b { 1 } else { 0 }),
            Value::Float(v) => Some(*v as u128),
            Value::Double(v) => Some(*v as u128),
            Value::Half(v) => Some(*v as u128),
            Value::Quad(v) => Some(*v as u128),
            Value::Null => None,
            Value::ResultOk(inner) => inner.to_u128(),
            Value::ResultErr(inner) => inner.to_u128(),
            Value::Cell(rc) => rc.borrow().to_u128(),
            Value::String(s) => {
                if let Ok(v) = s.parse::<u128>() {
                    Some(v)
                } else if let Ok(v) = s.parse::<f64>() {
                    Some(v as u128)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Attempt to convert the value to `f64`.
    pub fn to_f64(&self) -> Option<f64> {
        match self {
            Value::Float(v) => Some(*v as f64),
            Value::Double(v) => Some(*v),
            Value::Half(v) => Some(*v as f64),
            Value::Quad(v) => Some(*v),
            Value::Byte(v) => Some(*v as f64),
            Value::Short(v) => Some(*v as f64),
            Value::Int(v) => Some(*v as f64),
            Value::Long(v) => Some(*v as f64),
            Value::Vast(v) => Some(*v as f64),
            Value::Uvast(v) => Some(*v as f64),
            Value::Bool(_) => None,
            Value::Null => None,
            Value::ResultOk(inner) => inner.to_f64(),
            Value::ResultErr(inner) => inner.to_f64(),
            Value::Cell(rc) => rc.borrow().to_f64(),
            Value::String(s) => {
                if let Ok(v) = s.parse::<f64>() {
                    Some(v)
                } else if let Ok(v) = s.parse::<i64>() {
                    Some(v as f64)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Produce the user-facing display string for this value.
    /// Matches the old tree-walking interpreter's `display_string` output.
    pub fn display_string(&self) -> String {
        match self {
            Value::Void => "void".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Byte(v) => v.to_string(),
            Value::Short(v) => v.to_string(),
            Value::Int(v) => v.to_string(),
            Value::Long(v) => v.to_string(),
            Value::Vast(v) => v.to_string(),
            Value::Uvast(v) => v.to_string(),
            Value::Float(v) => v.to_string(),
            Value::Double(v) => v.to_string(),
            Value::Half(v) => v.to_string(),
            Value::Quad(v) => v.to_string(),
            Value::Char(c) => c.to_string(),
            Value::String(s) => (**s).clone(),
            Value::Null => "null".to_string(),
            Value::ResultOk(v) => format!("Ok({})", v.display_string()),
            Value::ResultErr(v) => format!("Err({})", v.display_string()),
            Value::Array { elements } => {
                let items: Vec<String> = elements.iter().map(|e| e.display_string()).collect();
                format!("[{}]", items.join(", "))
            }
            Value::Tuple { elements } => {
                let items: Vec<String> = elements.iter().map(|e| e.display_string()).collect();
                format!("({})", items.join(", "))
            }
            Value::ClassInstance {
                class_name, fields, ..
            } => {
                // HashMap iteration order is randomized per instance; sort by
                // field name so bytecode/WASM/native output is reproducible.
                let fields = fields.borrow();
                let mut entries: Vec<_> = fields.iter().collect();
                entries.sort_by(|a, b| a.0.cmp(b.0));
                let items: Vec<String> = entries
                    .into_iter()
                    .map(|(k, v)| format!("{}: {}", k, v.display_string()))
                    .collect();
                format!("{}({})", class_name, items.join(", "))
            }
            Value::EnumInstance {
                variant, fields, ..
            } => {
                if fields.is_empty() {
                    variant.to_string()
                } else {
                    let items: Vec<String> =
                        fields.iter().map(|v| v.display_string()).collect();
                    format!("{}({})", variant, items.join(", "))
                }
            }
            Value::Moved => "<moved>".to_string(),
            Value::Ref(idx) => format!("ref({})", idx),
            Value::RawPtr(idx) => format!("raw_ptr({})", idx),
            Value::Owned(v) => v.display_string(),
            Value::Function(idx) => format!("<fn #{}>", idx),
            Value::NativeFn(idx) => format!("<native fn #{}>", idx),
            Value::EnumVariant { variant, .. } => format!("<variant {}>", variant),
            Value::FileHandle(_) => "<file_handle>".to_string(),
            Value::Socket(_) => "<socket>".to_string(),
            Value::Listener(_) => "<listener>".to_string(),
            Value::Closure { func_idx, .. } => format!("<closure #{}>", func_idx),
            Value::Cell(rc) => rc.borrow().display_string(),
        }
    }

    /// Return the Titrate type name for this value.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Void => "void",
            Value::Null => "null",
            Value::Moved => "moved",
            Value::Bool(_) => "bool",
            Value::Byte(_) => "byte",
            Value::Short(_) => "short",
            Value::Int(_) => "int",
            Value::Long(_) => "long",
            Value::Vast(_) => "vast",
            Value::Uvast(_) => "uvast",
            Value::Float(_) => "float",
            Value::Double(_) => "double",
            Value::Half(_) => "half",
            Value::Quad(_) => "quad",
            Value::Char(_) => "char",
            Value::String(_) => "string",
            Value::ClassInstance { .. } => "class_instance",
            Value::EnumInstance { .. } => "enum_instance",
            Value::Array { .. } => "array",
            Value::Tuple { .. } => "tuple",
            Value::Owned(_) => "owned",
            Value::Ref(_) => "ref",
            Value::RawPtr(_) => "raw_ptr",
            Value::Function(_) => "function",
            Value::NativeFn(_) => "native_fn",
            Value::ResultOk(_) => "result",
            Value::ResultErr(_) => "result",
            Value::EnumVariant { .. } => "enum_variant",
            Value::FileHandle(_) => "FileHandle",
            Value::Socket(_) => "Socket",
            Value::Listener(_) => "Listener",
            Value::Closure { .. } => "closure",
            Value::Cell(_) => "cell",
        }
    }
}

/// Structural equality for `Value` — used by `EQ_I64`/`NE_I64` for Array/Tuple
/// element comparisons. Reference types (ClassInstance) use pointer equality;
/// primitives use value equality.
pub fn values_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Null, _) | (_, Value::Null) => false,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Byte(x), Value::Byte(y)) => x == y,
        (Value::Short(x), Value::Short(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Long(x), Value::Long(y)) => x == y,
        (Value::Vast(x), Value::Vast(y)) => x == y,
        (Value::Uvast(x), Value::Uvast(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => x.to_bits() == y.to_bits(),
        (Value::Double(x), Value::Double(y)) => x.to_bits() == y.to_bits(),
        (Value::Half(x), Value::Half(y)) => x.to_bits() == y.to_bits(),
        (Value::Quad(x), Value::Quad(y)) => x.to_bits() == y.to_bits(),
        (Value::Char(x), Value::Char(y)) => x == y,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::ClassInstance { fields: f1, class_name: cn1, .. }, Value::ClassInstance { fields: f2, class_name: cn2, .. }) => {
            if cn1 != cn2 {
                return false;
            }
            let m1 = f1.borrow();
            let m2 = f2.borrow();
            if m1.len() != m2.len() {
                return false;
            }
            m1.iter().all(|(k, v1)| {
                m2.get(k).is_some_and(|v2| values_eq(v1, v2))
            })
        }
        (Value::Array { elements: e1 }, Value::Array { elements: e2 }) => {
            e1.len() == e2.len() && e1.iter().zip(e2.iter()).all(|(x, y)| values_eq(x, y))
        }
        (Value::Tuple { elements: e1 }, Value::Tuple { elements: e2 }) => {
            e1.len() == e2.len() && e1.iter().zip(e2.iter()).all(|(x, y)| values_eq(x, y))
        }
        (Value::EnumInstance { enum_name: en1, variant: v1, fields: f1 },
         Value::EnumInstance { enum_name: en2, variant: v2, fields: f2 }) => {
            en1 == en2 && v1 == v2 && f1.len() == f2.len()
                && f1.iter().zip(f2.iter()).all(|(x, y)| values_eq(x, y))
        }
        (Value::EnumVariant { enum_name: en1, variant: v1, field_count: c1 },
         Value::EnumVariant { enum_name: en2, variant: v2, field_count: c2 }) => {
            en1 == en2 && v1 == v2 && c1 == c2
        }
        (
            Value::Closure { func_idx: a, upvalues: au },
            Value::Closure { func_idx: b, upvalues: bu },
        ) => {
            // Same code and the same captured cells (cell identity, not
            // contents). The native ABI carries a closure's captures as one
            // opaque `Long` capture-buffer word and rebuilds a fresh cell on
            // every crossing, so for native closures (code addresses above the
            // VM's u16 index space) those words compare by value -- but only
            // when the word is a real identity: a heap address, or zero for a
            // non-capturing closure. A small word is a captured *value* (an old
            // ABI or a VM closure that crossed the bridge), not an identity, so
            // two instances over equal-valued captures stay distinct instead
            // of colliding. Real VM cells always require identity.
            a == b
                && au.len() == bu.len()
                && au.iter().zip(bu.iter()).all(|(x, y)| {
                    Rc::ptr_eq(x, y)
                        || (*a > u16::MAX as usize
                            && matches!(
                                (&*x.borrow(), &*y.borrow()),
                                (Value::Long(p), Value::Long(q))
                                    if p == q && (*p == 0 || *p as u64 >= 0x10000)
                            ))
                })
        }
        (Value::Cell(a), Value::Cell(b)) => values_eq(&a.borrow(), &b.borrow()),
        (Value::Cell(rc), other) | (other, Value::Cell(rc)) => {
            values_eq(&rc.borrow(), other)
        }
        _ => false,
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    #[test]
    fn value_fits_in_two_cache_half_words() {
        let size = std::mem::size_of::<Value>();
        println!("Value = {}", size);
        assert!(size <= 32, "Value grew to {} bytes", size);
    }
}
