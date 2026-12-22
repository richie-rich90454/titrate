// Titrate Alpha 0.2 – bytecode virtual machine: json natives
// Precision in every step – richie-rich90454, 2026

use super::super::super::value::Value;
use std::collections::HashSet;
use std::rc::Rc;
use std::collections::HashMap;

const MAX_JSON_DEPTH: usize = 256;

pub(crate) fn native_json_parse(args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Json_parse: expected 1 argument (json string)".to_string());
    }
    let json_str = match &args[0] {
        Value::String(s) => s.as_str().trim().to_string(),
        _ => return Err("Json_parse: expected String argument".to_string()),
    };
    json_parse_value(&json_str).map(|(v, _)| v)
}

pub(crate) fn native_json_stringify(args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Json_stringify: expected 1 argument (value)".to_string());
    }
    Ok(Value::String(Rc::new(json_stringify_value(&args[0])?)))
}

/// Tracks recursion while stringifying so deep or cyclic values fail cleanly.
struct StringifyState {
    depth: usize,
    seen: HashSet<*const ()>,
}

pub(crate) fn json_stringify_value(value: &Value) -> Result<String, String> {
    let mut state = StringifyState {
        depth: 0,
        seen: HashSet::new(),
    };
    json_stringify_inner(value, &mut state)
}

fn json_stringify_inner(value: &Value, state: &mut StringifyState) -> Result<String, String> {
    if state.depth > MAX_JSON_DEPTH {
        return Err("Json_stringify: maximum nesting depth exceeded".to_string());
    }
    match value {
        Value::Null => Ok("null".to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        Value::Int(n) => Ok(n.to_string()),
        Value::Long(n) => Ok(n.to_string()),
        Value::Double(f) => {
            if f.is_nan() || f.is_infinite() {
                Ok("null".to_string())
            } else {
                let s = format!("{}", f);
                // Ensure decimal point for whole-number doubles
                if !s.contains('.') && !s.contains('e') && !s.contains('E') {
                    Ok(format!("{}.0", s))
                } else {
                    Ok(s)
                }
            }
        }
        Value::Float(f) => {
            if f.is_nan() || f.is_infinite() {
                Ok("null".to_string())
            } else {
                let s = format!("{}", f);
                if !s.contains('.') && !s.contains('e') && !s.contains('E') {
                    Ok(format!("{}.0", s))
                } else {
                    Ok(s)
                }
            }
        }
        Value::String(s) => Ok(json_escape_string(s)),
        Value::Array { elements } => {
            state.depth += 1;
            let mut items = Vec::with_capacity(elements.len());
            for element in elements {
                items.push(json_stringify_inner(element, state)?);
            }
            state.depth -= 1;
            Ok(format!("[{}]", items.join(", ")))
        }
        Value::ClassInstance { fields, .. } => {
            let ptr = Rc::as_ptr(fields) as *const ();
            if !state.seen.insert(ptr) {
                return Err("Json_stringify: circular reference".to_string());
            }
            state.depth += 1;
            let result = (|| {
                let borrowed = fields.borrow();
                // Check if this is a HashMap representation (has _keys and _values)
                if let (Some(Value::Array { elements: keys }), Some(Value::Array { elements: values })) =
                    (borrowed.get("_keys"), borrowed.get("_values"))
                {
                    let mut items = Vec::with_capacity(keys.len());
                    for (k, v) in keys.iter().zip(values.iter()) {
                        items.push(format!(
                            "{}: {}",
                            json_stringify_inner(k, state)?,
                            json_stringify_inner(v, state)?
                        ));
                    }
                    Ok(format!("{{{}}}", items.join(", ")))
                } else {
                    // Generic class instance: serialize all fields
                    let mut items = Vec::with_capacity(borrowed.len());
                    for (k, v) in borrowed.iter() {
                        items.push(format!(
                            "{}: {}",
                            json_escape_string(k),
                            json_stringify_inner(v, state)?
                        ));
                    }
                    Ok(format!("{{{}}}", items.join(", ")))
                }
            })();
            state.depth -= 1;
            state.seen.remove(&ptr);
            result
        }
        Value::Void => Ok("null".to_string()),
        // Fallback for other types
        _ => Ok(json_escape_string(&value_to_string(value))),
    }
}

fn json_escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn value_to_string(value: &Value) -> String {
    match value {
        Value::Void => "void".to_string(),
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Byte(v) => format!("{}b", v),
        Value::Short(v) => format!("{}s", v),
        Value::Int(v) => v.to_string(),
        Value::Long(v) => format!("{}L", v),
        Value::Vast(v) => format!("{}V", v),
        Value::Uvast(v) => format!("{}U", v),
        Value::Float(v) => format!("{}f", v),
        Value::Double(v) => format!("{}d", v),
        Value::Half(v) => format!("{}h", v),
        Value::Quad(v) => format!("{}q", v),
        Value::Char(c) => c.to_string(),
        Value::String(s) => s.to_string(),
        Value::Array { elements } => {
            let items: Vec<String> = elements.iter().map(value_to_string).collect();
            format!("[{}]", items.join(", "))
        }
        Value::ClassInstance { class_name, fields, .. } => {
            let borrowed = fields.borrow();
            let items: Vec<String> = borrowed.iter()
                .map(|(k, v)| format!("{}: {}", k, value_to_string(v)))
                .collect();
            format!("{}({})", class_name, items.join(", "))
        }
        _ => format!("{:?}", value),
    }
}

/// Simple recursive-descent JSON parser.
/// Returns (Value, remaining_string) on success.
pub(crate) fn json_parse_value(input: &str) -> Result<(Value, &str), String> {
    json_parse_value_at_depth(input, 0)
}

fn json_parse_value_at_depth(input: &str, depth: usize) -> Result<(Value, &str), String> {
    if depth > MAX_JSON_DEPTH {
        return Err("Json_parse: maximum nesting depth exceeded".to_string());
    }
    let input = input.trim_start();
    if input.is_empty() {
        return Err("Json_parse: unexpected end of input".to_string());
    }
    if let Some(stripped) = input.strip_prefix("null") {
        return Ok((Value::Null, stripped));
    }
    if let Some(stripped) = input.strip_prefix("true") {
        return Ok((Value::Bool(true), stripped));
    }
    if let Some(stripped) = input.strip_prefix("false") {
        return Ok((Value::Bool(false), stripped));
    }
    if input.starts_with('"') {
        return json_parse_string(input);
    }
    if input.starts_with('[') {
        return json_parse_array_at_depth(input, depth);
    }
    if input.starts_with('{') {
        return json_parse_object_at_depth(input, depth);
    }
    // Number
    json_parse_number(input)
}

pub(crate) fn json_parse_string(input: &str) -> Result<(Value, &str), String> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || bytes[0] != b'"' {
        return Err("Json_parse: expected '\"'".to_string());
    }
    let mut i = 1;
    let mut result = String::new();
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                if i + 1 >= bytes.len() {
                    return Err("Json_parse: unexpected end of string escape".to_string());
                }
                i += 1;
                match bytes[i] {
                    b'"' => result.push('"'),
                    b'\\' => result.push('\\'),
                    b'/' => result.push('/'),
                    b'n' => result.push('\n'),
                    b'r' => result.push('\r'),
                    b't' => result.push('\t'),
                    b'u' => {
                        // Parse 4 hex digits for Unicode escape
                        if i + 4 >= bytes.len() {
                            return Err("JSON: incomplete unicode escape".to_string());
                        }
                        let hex: String = bytes[i+1..i+5].iter().map(|&b| b as char).collect();
                        match u32::from_str_radix(&hex, 16) {
                            Ok(code_point) => {
                                // Handle UTF-16 surrogate pairs
                                if (0xD800..=0xDBFF).contains(&code_point) {
                                    // High surrogate: expect a low surrogate \uXXXX next
                                    if i + 10 < bytes.len()
                                        && bytes[i+5] == b'\\'
                                        && bytes[i+6] == b'u'
                                    {
                                        let low_hex: String = bytes[i+7..i+11]
                                            .iter()
                                            .map(|&b| b as char)
                                            .collect();
                                        match u32::from_str_radix(&low_hex, 16) {
                                            Ok(low_cp) if (0xDC00..=0xDFFF).contains(&low_cp) => {
                                                let combined = 0x10000
                                                    + (code_point - 0xD800) * 0x400
                                                    + (low_cp - 0xDC00);
                                                if let Some(ch) = char::from_u32(combined) {
                                                    result.push(ch);
                                                    i += 10;
                                                } else {
                                                    return Err(
                                                        "JSON: invalid unicode code point"
                                                            .to_string(),
                                                    );
                                                }
                                            }
                                            _ => {
                                                return Err(
                                                    "JSON: invalid low surrogate".to_string()
                                                )
                                            }
                                        }
                                    } else {
                                        return Err(
                                            "JSON: expected low surrogate after high surrogate"
                                                .to_string(),
                                        );
                                    }
                                } else if (0xDC00..=0xDFFF).contains(&code_point) {
                                    // Unexpected low surrogate without preceding high surrogate
                                    return Err(
                                        "JSON: unexpected low surrogate".to_string()
                                    );
                                } else if let Some(ch) = char::from_u32(code_point) {
                                    result.push(ch);
                                    i += 4;
                                } else {
                                    return Err("JSON: invalid unicode code point".to_string());
                                }
                            }
                            Err(_) => return Err("JSON: invalid unicode escape".to_string()),
                        }
                    }
                    _ => result.push(bytes[i] as char),
                }
                i += 1;
            }
            b'"' => {
                return Ok((Value::String(Rc::new(result)), &input[i + 1..]));
            }
            b => {
                result.push(b as char);
                i += 1;
            }
        }
    }
    Err("Json_parse: unterminated string".to_string())
}

pub(crate) fn json_parse_number(input: &str) -> Result<(Value, &str), String> {
    let mut i = 0;
    let bytes = input.as_bytes();
    let start = 0;
    if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
        i += 1;
    }
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let mut is_float = if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        true
    } else {
        false
    };
    // Handle exponent - any number with an exponent is a float
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        is_float = true;
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    let num_str = &input[start..i];
    if is_float {
        match num_str.parse::<f64>() {
            Ok(f) => Ok((Value::Double(f), &input[i..])),
            Err(_) => Err(format!("Json_parse: invalid number '{}'", num_str)),
        }
    } else {
        // Try i64 first; if the value is too large for i64, fall back to f64
        // so very large integers (e.g. u64::MAX) don't cause a parse error.
        match num_str.parse::<i64>() {
            Ok(n) => Ok((Value::Long(n), &input[i..])),
            Err(_) => match num_str.parse::<f64>() {
                Ok(f) => Ok((Value::Double(f), &input[i..])),
                Err(_) => Err(format!("Json_parse: invalid number '{}'", num_str)),
            },
        }
    }
}

fn json_parse_array_at_depth(input: &str, depth: usize) -> Result<(Value, &str), String> {
    let mut rest = input[1..].trim_start(); // skip '['
    let mut elements = Vec::new();
    if let Some(stripped) = rest.strip_prefix(']') {
        return Ok((array_to_class_instance(elements), stripped));
    }
    loop {
        let (val, remaining) = json_parse_value_at_depth(rest, depth + 1)?;
        elements.push(val);
        rest = remaining.trim_start();
        if let Some(stripped) = rest.strip_prefix(']') {
            return Ok((array_to_class_instance(elements), stripped));
        }
        if !rest.starts_with(',') {
            return Err("Json_parse: expected ',' or ']' in array".to_string());
        }
        rest = rest[1..].trim_start();
    }
}

/// Wrap a Vec<Value> into a ClassInstance that mirrors Titrate's ArrayList
/// representation (class_name "ArrayList" with an "_elements" field). This
/// allows Titrate code to call .size()/.get(i)/etc. on parsed JSON arrays
/// directly, and to be detected via `value is ArrayList`.
fn array_to_class_instance(elements: Vec<Value>) -> Value {
    let mut al_fields = HashMap::new();
    al_fields.insert("_elements".to_string(), Value::Array { elements });
    Value::ClassInstance {
        class_name: Rc::new("ArrayList".to_string()),
        fields: Rc::new(std::cell::RefCell::new(al_fields)),
        vtable: Rc::new(HashMap::new()),
    }
}

fn json_parse_object_at_depth(input: &str, depth: usize) -> Result<(Value, &str), String> {
    let mut rest = input[1..].trim_start(); // skip '{'
    let mut keys = Vec::new();
    let mut values = Vec::new();
    if let Some(stripped) = rest.strip_prefix('}') {
        let mut fields = HashMap::new();
        fields.insert("_keys".to_string(), Value::Array { elements: keys });
        fields.insert("_values".to_string(), Value::Array { elements: values });
        return Ok((Value::ClassInstance {
            class_name: Rc::new("HashMap".to_string()),
            fields: Rc::new(std::cell::RefCell::new(fields)),
            vtable: Rc::new(HashMap::new()),
        }, stripped));
    }
    loop {
        // Parse key (must be a string)
        let (key_val, remaining) = json_parse_value_at_depth(rest, depth + 1)?;
        let key_str = match &key_val {
            Value::String(s) => s.as_str().to_string(),
            _ => return Err("Json_parse: object key must be a string".to_string()),
        };
        rest = remaining.trim_start();
        if !rest.starts_with(':') {
            return Err("Json_parse: expected ':' in object".to_string());
        }
        rest = rest[1..].trim_start();
        // Parse value
        let (val, remaining) = json_parse_value_at_depth(rest, depth + 1)?;
        keys.push(Value::String(Rc::new(key_str)));
        values.push(val);
        rest = remaining.trim_start();
        if let Some(stripped) = rest.strip_prefix('}') {
            let mut fields = HashMap::new();
            fields.insert("_keys".to_string(), Value::Array { elements: keys });
            fields.insert("_values".to_string(), Value::Array { elements: values });
            return Ok((Value::ClassInstance {
                class_name: Rc::new("HashMap".to_string()),
                fields: Rc::new(std::cell::RefCell::new(fields)),
                vtable: Rc::new(HashMap::new()),
            }, stripped));
        }
        if !rest.starts_with(',') {
            return Err("Json_parse: expected ',' or '}' in object".to_string());
        }
        rest = rest[1..].trim_start();
    }
}

// ---------------------------------------------------------------------------
// JsonValue instance methods (called from LLVM codegen via native bridge)
// ---------------------------------------------------------------------------

/// Helper: extract the `kind` string from a JsonValue ClassInstance.
fn jv_kind(args: &[Value]) -> Result<String, String> {
    match args.first() {
        Some(Value::ClassInstance { fields, .. }) => {
            let borrowed = fields.borrow();
            match borrowed.get("kind") {
                Some(Value::String(s)) => Ok(s.to_string()),
                _ => Err("JsonValue method: missing 'kind' field".to_string()),
            }
        }
        _ => Err("JsonValue method: expected JsonValue instance".to_string()),
    }
}

pub(crate) fn native_jsonvalue_is_null(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(jv_kind(args)? == "null"))
}

pub(crate) fn native_jsonvalue_is_bool(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(jv_kind(args)? == "bool"))
}

pub(crate) fn native_jsonvalue_is_number(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(jv_kind(args)? == "number"))
}

pub(crate) fn native_jsonvalue_is_string(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(jv_kind(args)? == "string"))
}

pub(crate) fn native_jsonvalue_is_array(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(jv_kind(args)? == "array"))
}

pub(crate) fn native_jsonvalue_is_object(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(jv_kind(args)? == "object"))
}

pub(crate) fn native_jsonvalue_as_bool(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::ClassInstance { fields, .. }) => {
            let borrowed = fields.borrow();
            match borrowed.get("boolVal") {
                Some(b) => Ok(b.clone()),
                _ => Err("JsonValue.asBool: missing 'boolVal' field".to_string()),
            }
        }
        _ => Err("JsonValue.asBool: expected JsonValue instance".to_string()),
    }
}

pub(crate) fn native_jsonvalue_as_number(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::ClassInstance { fields, .. }) => {
            let borrowed = fields.borrow();
            match borrowed.get("numVal") {
                Some(n) => Ok(n.clone()),
                _ => Err("JsonValue.asNumber: missing 'numVal' field".to_string()),
            }
        }
        _ => Err("JsonValue.asNumber: expected JsonValue instance".to_string()),
    }
}

pub(crate) fn native_jsonvalue_as_string(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::ClassInstance { fields, .. }) => {
            let borrowed = fields.borrow();
            match borrowed.get("strVal") {
                Some(s) => Ok(s.clone()),
                _ => Err("JsonValue.asString: missing 'strVal' field".to_string()),
            }
        }
        _ => Err("JsonValue.asString: expected JsonValue instance".to_string()),
    }
}

pub(crate) fn native_jsonvalue_as_array(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::ClassInstance { fields, .. }) => {
            let borrowed = fields.borrow();
            match borrowed.get("arrayVal") {
                Some(a) => Ok(a.clone()),
                _ => Err("JsonValue.asArray: missing 'arrayVal' field".to_string()),
            }
        }
        _ => Err("JsonValue.asArray: expected JsonValue instance".to_string()),
    }
}

pub(crate) fn native_jsonvalue_as_object(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::ClassInstance { fields, .. }) => {
            let borrowed = fields.borrow();
            match borrowed.get("objVal") {
                Some(o) => Ok(o.clone()),
                _ => Err("JsonValue.asObject: missing 'objVal' field".to_string()),
            }
        }
        _ => Err("JsonValue.asObject: expected JsonValue instance".to_string()),
    }
}

pub(crate) fn native_jsonvalue_size(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::ClassInstance { fields, .. }) => {
            let borrowed = fields.borrow();
            let kind = match borrowed.get("kind") {
                Some(Value::String(s)) => s.to_string(),
                _ => return Err("JsonValue.size: missing 'kind' field".to_string()),
            };
            if kind == "array" {
                match borrowed.get("arrayVal") {
                    Some(Value::ClassInstance { fields: af, .. }) => {
                        let af_borrowed = af.borrow();
                        match af_borrowed.get("_elements") {
                            Some(Value::Array { elements }) => Ok(Value::Int(elements.len() as i32)),
                            _ => Ok(Value::Int(0)),
                        }
                    }
                    _ => Ok(Value::Int(0)),
                }
            } else if kind == "object" {
                match borrowed.get("objVal") {
                    Some(Value::ClassInstance { fields: of, .. }) => {
                        let of_borrowed = of.borrow();
                        let keys = of_borrowed.get("_keys").and_then(|v| match v {
                            Value::Array { elements } => Some(elements.len()),
                            _ => None,
                        });
                        let vals = of_borrowed.get("_values").and_then(|v| match v {
                            Value::Array { elements } => Some(elements.len()),
                            _ => None,
                        });
                        let size = keys.or(vals).unwrap_or(0);
                        Ok(Value::Int(size as i32))
                    }
                    _ => Ok(Value::Int(0)),
                }
            } else {
                Ok(Value::Int(0))
            }
        }
        _ => Err("JsonValue.size: expected JsonValue instance".to_string()),
    }
}

pub(crate) fn native_jsonvalue_has_key(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("JsonValue.hasKey: expected 2 arguments".to_string());
    }
    match &args[0] {
        Value::ClassInstance { fields, .. } => {
            let borrowed = fields.borrow();
            let kind = match borrowed.get("kind") {
                Some(Value::String(s)) => s.to_string(),
                _ => return Err("JsonValue.hasKey: missing 'kind' field".to_string()),
            };
            if kind == "object" {
                if let Some(Value::ClassInstance { fields: of, .. }) = borrowed.get("objVal") {
                    let of_borrowed = of.borrow();
                    let key = match &args[1] {
                        Value::String(s) => s.clone(),
                        _ => return Err("JsonValue.hasKey: key must be a string".to_string()),
                    };
                    let has = of_borrowed.get("_keys").is_some_and(|v| match v {
                        Value::Array { elements } => {
                            elements.iter().any(|e| matches!(e, Value::String(s) if s == &key))
                        }
                        _ => false,
                    });
                    return Ok(Value::Bool(has));
                }
                Ok(Value::Bool(false))
            } else {
                Ok(Value::Bool(false))
            }
        }
        _ => Err("JsonValue.hasKey: expected JsonValue instance".to_string()),
    }
}

pub(crate) fn native_jsonvalue_keys(args: &[Value]) -> Result<Value, String> {
    match &args[0] {
        Value::ClassInstance { fields, .. } => {
            let borrowed = fields.borrow();
            let kind = match borrowed.get("kind") {
                Some(Value::String(s)) => s.to_string(),
                _ => return Err("JsonValue.keys: missing 'kind' field".to_string()),
            };
            if kind == "object" {
                if let Some(Value::ClassInstance { fields: of, .. }) = borrowed.get("objVal") {
                    let of_borrowed = of.borrow();
                    if let Some(Value::Array { elements }) = of_borrowed.get("_keys") {
                        let keys: Vec<Value> = elements.iter()
                            .filter_map(|e| match e {
                                Value::String(s) => Some(Value::String(s.clone())),
                                _ => None,
                            })
                            .collect();
                        return Ok(Value::Array { elements: keys });
                    }
                }
                Ok(Value::Array { elements: vec![] })
            } else {
                Ok(Value::Array { elements: vec![] })
            }
        }
        _ => Err("JsonValue.keys: expected JsonValue instance".to_string()),
    }
}

