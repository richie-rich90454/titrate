// Titrate Alpha 0.2 – bytecode virtual machine: string natives
// Precision in every step – richie-rich90454, 2026

use super::super::super::value::Value;
use super::NativeContext;
use std::rc::Rc;

pub(crate) fn native_string_trim_start(args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("String_trimStart: expected 1 argument".to_string());
    }
    match &args[0] {
        Value::String(s) => Ok(Value::String(Rc::new(s.trim_start().to_string()))),
        _ => Err("String_trimStart: expected String argument".to_string()),
    }
}

pub(crate) fn native_string_trim_end(args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("String_trimEnd: expected 1 argument".to_string());
    }
    match &args[0] {
        Value::String(s) => Ok(Value::String(Rc::new(s.trim_end().to_string()))),
        _ => Err("String_trimEnd: expected String argument".to_string()),
    }
}

pub(crate) fn native_string_starts_with(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("String_startsWith: expected 2 arguments (string, prefix)".to_string());
    }
    match (&args[0], &args[1]) {
        (Value::String(s), Value::String(prefix)) => Ok(Value::Bool(s.starts_with(prefix.as_str()))),
        _ => Err("String_startsWith: expected (String, String)".to_string()),
    }
}

pub(crate) fn native_string_ends_with(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("String_endsWith: expected 2 arguments (string, suffix)".to_string());
    }
    match (&args[0], &args[1]) {
        (Value::String(s), Value::String(suffix)) => Ok(Value::Bool(s.ends_with(suffix.as_str()))),
        _ => Err("String_endsWith: expected (String, String)".to_string()),
    }
}

pub(crate) fn native_string_pad_left_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    if args.len() < 3 {
        return Err("String_padLeft: expected 3 arguments (string, width, char/string)".to_string());
    }
    match (&args[0], &args[1], &args[2]) {
        (Value::String(s), Value::Int(width), Value::Char(pad_char)) => {
            let char_count = s.chars().count();
            let pad_count = (super::checked_len_ctx(ctx,i64::from(*width), "String_pad")?).saturating_sub(char_count);
            let padding: String = std::iter::repeat_n(*pad_char, pad_count).collect();
            let padded = format!("{}{}", padding, s.as_str());
            Ok(Value::String(Rc::new(padded)))
        }
        (Value::String(s), Value::Long(width), Value::Char(pad_char)) => {
            let char_count = s.chars().count();
            let pad_count = (super::checked_len_ctx(ctx,*width, "String_pad")?).saturating_sub(char_count);
            let padding: String = std::iter::repeat_n(*pad_char, pad_count).collect();
            let padded = format!("{}{}", padding, s.as_str());
            Ok(Value::String(Rc::new(padded)))
        }
        (Value::String(s), Value::Int(width), Value::String(pad_str)) => {
            let pad_char = pad_str.chars().next().unwrap_or(' ');
            let char_count = s.chars().count();
            let pad_count = (super::checked_len_ctx(ctx,i64::from(*width), "String_pad")?).saturating_sub(char_count);
            let padding: String = std::iter::repeat_n(pad_char, pad_count).collect();
            let padded = format!("{}{}", padding, s.as_str());
            Ok(Value::String(Rc::new(padded)))
        }
        (Value::String(s), Value::Long(width), Value::String(pad_str)) => {
            let pad_char = pad_str.chars().next().unwrap_or(' ');
            let char_count = s.chars().count();
            let pad_count = (super::checked_len_ctx(ctx,*width, "String_pad")?).saturating_sub(char_count);
            let padding: String = std::iter::repeat_n(pad_char, pad_count).collect();
            let padded = format!("{}{}", padding, s.as_str());
            Ok(Value::String(Rc::new(padded)))
        }
        _ => Err("String_padLeft: expected (String, Int/Long, Char/String)".to_string()),
    }
}

pub(crate) fn native_string_pad_right_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    if args.len() < 3 {
        return Err("String_padRight: expected 3 arguments (string, width, char/string)".to_string());
    }
    match (&args[0], &args[1], &args[2]) {
        (Value::String(s), Value::Int(width), Value::Char(pad_char)) => {
            let char_count = s.chars().count();
            let pad_count = (super::checked_len_ctx(ctx,i64::from(*width), "String_pad")?).saturating_sub(char_count);
            let padding: String = std::iter::repeat_n(*pad_char, pad_count).collect();
            let padded = format!("{}{}", s.as_str(), padding);
            Ok(Value::String(Rc::new(padded)))
        }
        (Value::String(s), Value::Long(width), Value::Char(pad_char)) => {
            let char_count = s.chars().count();
            let pad_count = (super::checked_len_ctx(ctx,*width, "String_pad")?).saturating_sub(char_count);
            let padding: String = std::iter::repeat_n(*pad_char, pad_count).collect();
            let padded = format!("{}{}", s.as_str(), padding);
            Ok(Value::String(Rc::new(padded)))
        }
        (Value::String(s), Value::Int(width), Value::String(pad_str)) => {
            let pad_char = pad_str.chars().next().unwrap_or(' ');
            let char_count = s.chars().count();
            let pad_count = (super::checked_len_ctx(ctx,i64::from(*width), "String_pad")?).saturating_sub(char_count);
            let padding: String = std::iter::repeat_n(pad_char, pad_count).collect();
            let padded = format!("{}{}", s.as_str(), padding);
            Ok(Value::String(Rc::new(padded)))
        }
        (Value::String(s), Value::Long(width), Value::String(pad_str)) => {
            let pad_char = pad_str.chars().next().unwrap_or(' ');
            let char_count = s.chars().count();
            let pad_count = (super::checked_len_ctx(ctx,*width, "String_pad")?).saturating_sub(char_count);
            let padding: String = std::iter::repeat_n(pad_char, pad_count).collect();
            let padded = format!("{}{}", s.as_str(), padding);
            Ok(Value::String(Rc::new(padded)))
        }
        _ => Err("String_padRight: expected (String, Int/Long, Char/String)".to_string()),
    }
}

pub(crate) fn native_string_to_uppercase(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => Ok(Value::String(Rc::new(s.to_uppercase()))),
        _ => Err("String_toUpperCase: expected a String argument".to_string()),
    }
}

pub(crate) fn native_string_to_lower_case(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => Ok(Value::String(Rc::new(s.to_lowercase()))),
        _ => Err("String_toLowerCase: expected a String argument".to_string()),
    }
}

pub(crate) fn native_string_replace(args: &[Value]) -> Result<Value, String> {
    if args.len() < 3 {
        return Err("String_replace: expected 3 arguments (input, target, replacement)".to_string());
    }
    let input = match &args[0] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("String_replace: expected String input".to_string()),
    };
    let target = match &args[1] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("String_replace: expected String target".to_string()),
    };
    let replacement = match &args[2] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("String_replace: expected String replacement".to_string()),
    };
    Ok(Value::String(Rc::new(input.replace(&target, &replacement))))
}

pub(crate) fn native_string_from_char_code(args: &[Value]) -> Result<Value, String> {
    let code = match args.first() {
        Some(Value::Int(c)) => *c as u32,
        Some(Value::Long(c)) => *c as u32,
        _ => return Err("String_fromCharCode: expected an Int code point".to_string()),
    };
    let s = char::from_u32(code).unwrap_or('\0').to_string();
    Ok(Value::String(Rc::new(s)))
}

pub(crate) fn native_string_char_at(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("String_charAt: expected 2 arguments (string, index)".to_string());
    }
    let s = match &args[0] {
        Value::String(s) => s.as_str(),
        _ => return Err("String_charAt: expected String argument".to_string()),
    };
    let idx = args[1].to_i64().unwrap_or(0);
    if idx < 0 {
        return Err(format!("String_charAt: index {} out of bounds", idx));
    }
    if s.is_ascii() {
        return match s.as_bytes().get(idx as usize) {
            Some(b) => Ok(Value::String(Rc::new((*b as char).to_string()))),
            None => Err(format!("String_charAt: index {} out of bounds for string of length {}", idx, s.len())),
        };
    }
    match s.chars().nth(idx as usize) {
        Some(c) => Ok(Value::String(Rc::new(c.to_string()))),
        None => Err(format!(
            "String_charAt: index {} out of bounds for string of length {}",
            idx,
            s.chars().count()
        )),
    }
}

pub(crate) fn native_string_index_of(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("String_indexOf: expected 2 arguments (string, substring)".to_string());
    }
    let s = match &args[0] {
        Value::String(s) => s.as_str(),
        _ => return Err("String_indexOf: expected String argument".to_string()),
    };
    let pattern = match &args[1] {
        Value::String(p) => p.as_str(),
        _ => return Err("String_indexOf: expected String pattern".to_string()),
    };
    match s.find(pattern) {
        // Indices are character offsets, matching String.charAt and the
        // pure-Titrate String module; a byte offset would point inside a
        // multi-byte character.
        Some(idx) => Ok(Value::Int(s[..idx].chars().count() as i32)),
        None => Ok(Value::Int(-1)),
    }
}

pub(crate) fn native_string_substring(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("String_substring: expected 2 or 3 arguments (string, start[, end])".to_string());
    }
    let s = match &args[0] {
        Value::String(s) => s.as_str(),
        _ => return Err("String_substring: expected String argument".to_string()),
    };
    let chars: Vec<char> = s.chars().collect();
    let len = chars.len() as i64;
    let start = args[1].to_i64().unwrap_or(0);
    let end = if args.len() > 2 { args[2].to_i64().unwrap_or(len) } else { len };
    // Character offsets, matching String.charAt and String.length. Slicing
    // the UTF-8 bytes would panic or return a partial character.
    //
    // Out-of-range ends clamp and an inverted range yields the empty string,
    // exactly like the pure-Titrate String.substring (the VM's reference
    // implementation, which loops `while i < end && i < length`). A negative
    // index stays an error: the module would call String.charAt(-1).
    if start < 0 || end < 0 {
        return Err(format!("String_substring: invalid range {}..{}", start, end));
    }
    let start = start.min(len);
    let end = end.min(len);
    if start >= end {
        return Ok(Value::String(Rc::new(String::new())));
    }
    let out: String = chars[start as usize..end as usize].iter().collect();
    Ok(Value::String(Rc::new(out)))
}

pub(crate) fn native_string_contains(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("String_contains: expected 2 arguments (string, substring)".to_string());
    }
    match (&args[0], &args[1]) {
        (Value::String(s), Value::String(sub)) => Ok(Value::Bool(s.contains(sub.as_str()))),
        _ => Err("String_contains: expected (String, String)".to_string()),
    }
}

pub(crate) fn native_string_join(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("String_join: expected 2 arguments (list, separator)".to_string());
    }
    let sep = match &args[1] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("String_join: expected String separator".to_string()),
    };
    // Collect elements into a Vec<Value> so we can release the borrow.
    let items: Vec<Value> = match &args[0] {
        Value::Array { elements } => elements.clone(),
        Value::ClassInstance { class_name, fields, .. } if class_name.starts_with("ArrayList") => {
            let borrowed = fields.borrow();
            match borrowed.get("_elements") {
                Some(Value::Array { elements }) => elements.clone(),
                _ => return Err("String_join: ArrayList has no _elements field".to_string()),
            }
        }
        _ => return Err(format!("String_join: expected Array or ArrayList, got {:?}", args[0])),
    };
    let mut result = String::new();
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            result.push_str(&sep);
        }
        match item {
            Value::String(s) => result.push_str(s),
            other => result.push_str(&format!("{:?}", other)),
        }
    }
    Ok(Value::String(Rc::new(result)))
}

trusted_natives! {
    native_string_pad_left => native_string_pad_left_ctx,
    native_string_pad_right => native_string_pad_right_ctx,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sv(text: &str) -> Value {
        Value::String(Rc::new(text.to_string()))
    }

    fn text_of(v: Value) -> String {
        match v {
            Value::String(s) => s.to_string(),
            other => panic!("expected a string, got {:?}", other),
        }
    }

    // Indices are character offsets, like String.charAt and String.length;
    // byte offsets would cut a multi-byte character in half.
    #[test]
    fn substring_uses_character_offsets() {
        let out = native_string_substring(&[sv("a¬b"), Value::Int(1), Value::Int(2)])
            .expect("substring");
        assert_eq!(text_of(out), "¬");
        let tail =
            native_string_substring(&[sv("a¬b"), Value::Int(1)]).expect("substring to end");
        assert_eq!(text_of(tail), "¬b");
    }

    #[test]
    fn substring_clamps_out_of_range_like_the_stdlib() {
        let out = native_string_substring(&[sv("abc"), Value::Int(0), Value::Int(4)])
            .expect("end past the length clamps");
        assert_eq!(text_of(out), "abc");
        let out = native_string_substring(&[sv("abc"), Value::Int(2), Value::Int(1)])
            .expect("inverted range is empty");
        assert_eq!(text_of(out), "");
        assert!(native_string_substring(&[sv("abc"), Value::Int(-1), Value::Int(2)]).is_err());
    }

    #[test]
    fn index_of_reports_character_offsets() {
        let out = native_string_index_of(&[sv("a¬b"), sv("b")]).expect("indexOf");
        match out {
            Value::Int(i) => assert_eq!(i, 2),
            other => panic!("expected an int, got {:?}", other),
        }
    }
}

