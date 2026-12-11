// Tar archive natives: parse/build the flat string format used by
// lib/tt/compression/Tar.tr ("name|size|mode|mtime|isDir|isLink|link|data;...").
//
// The Titrate string type is UTF-8, so payloads are carried as text. Binary
// members survive only as long as they are valid UTF-8; that is a limit of the
// existing .tr API, not of this parser.

use super::super::super::value::Value;
use std::rc::Rc;

const BLOCK: usize = 512;

fn field_str(header: &[u8], start: usize, len: usize) -> String {
    let slice = &header[start..start + len];
    let end = slice.iter().position(|b| *b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).trim_end().to_string()
}

fn octal(bytes: &[u8]) -> i64 {
    let text = String::from_utf8_lossy(bytes);
    let digits: String = text.chars().filter(|c| ('0'..='7').contains(c)).collect();
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        0
    } else {
        i64::from_str_radix(digits, 8).unwrap_or(0)
    }
}

fn write_field(header: &mut [u8], start: usize, len: usize, text: &str) {
    let bytes = text.as_bytes();
    let n = bytes.len().min(len);
    header[start..start + n].copy_from_slice(&bytes[..n]);
}

fn write_octal(header: &mut [u8], start: usize, len: usize, value: i64) {
    let text = format!("{:0width$o}", value.max(0), width = len - 1);
    write_field(header, start, len - 1, &text);
    header[start + len - 1] = 0;
}

pub(crate) fn native_tar_parse(args: &[Value]) -> Result<Value, String> {
    let data = match args.first() {
        Some(Value::String(s)) => s.as_bytes().to_vec(),
        _ => return Err("Tar_parse: expected a String archive".to_string()),
    };
    let mut out = String::new();
    let mut offset = 0usize;
    while offset + BLOCK <= data.len() {
        let header = &data[offset..offset + BLOCK];
        if header.iter().all(|b| *b == 0) {
            break;
        }
        let name = field_str(header, 0, 100);
        let mode = octal(&header[100..108]);
        let size = octal(&header[124..136]);
        let mtime = octal(&header[136..148]);
        let typeflag = header[156];
        let link = field_str(header, 157, 100);
        let prefix = field_str(header, 345, 155);
        let full = if prefix.is_empty() {
            name
        } else {
            format!("{}/{}", prefix, name)
        };
        let is_dir = typeflag == b'5' || full.ends_with('/');
        let is_link = typeflag == b'1' || typeflag == b'2';
        let body_start = offset + BLOCK;
        let body_end = (body_start + size.max(0) as usize).min(data.len());
        let body = String::from_utf8_lossy(&data[body_start..body_end]).to_string();
        if !out.is_empty() {
            out.push(';');
        }
        out.push_str(&format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            full,
            size,
            mode,
            mtime,
            i32::from(is_dir),
            i32::from(is_link),
            link,
            body
        ));
        offset = body_start + ((size.max(0) as usize).div_ceil(BLOCK)) * BLOCK;
    }
    Ok(Value::String(Rc::new(out)))
}

pub(crate) fn native_tar_build(args: &[Value]) -> Result<Value, String> {
    let serialized = match args.first() {
        Some(Value::String(s)) => s.to_string(),
        _ => return Err("Tar_build: expected a String entry list".to_string()),
    };
    let mut out: Vec<u8> = Vec::new();
    for part in serialized.split(';') {
        if part.is_empty() {
            continue;
        }
        let mut fields = part.splitn(8, '|');
        let name = fields.next().unwrap_or("");
        let _size: i64 = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let mode: i64 = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0o644);
        let mtime: i64 = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let is_dir = fields.next().unwrap_or("0") == "1";
        let is_link = fields.next().unwrap_or("0") == "1";
        let link = fields.next().unwrap_or("");
        let body = fields.next().unwrap_or("");
        let mut header = [0u8; BLOCK];
        write_field(&mut header, 0, 100, name);
        write_octal(&mut header, 100, 8, mode);
        write_octal(&mut header, 108, 8, 0);
        write_octal(&mut header, 116, 8, 0);
        write_octal(
            &mut header,
            124,
            12,
            if is_dir || is_link { 0 } else { body.len() as i64 },
        );
        write_octal(&mut header, 136, 12, mtime);
        for b in &mut header[148..156] {
            *b = b' ';
        }
        header[156] = if is_dir {
            b'5'
        } else if is_link {
            b'2'
        } else {
            b'0'
        };
        write_field(&mut header, 157, 100, link);
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let checksum: u32 = header.iter().map(|b| *b as u32).sum();
        let chk = format!("{:06o}\0 ", checksum);
        header[148..156].copy_from_slice(&chk.as_bytes()[..8]);
        out.extend_from_slice(&header);
        if !is_dir && !is_link {
            out.extend_from_slice(body.as_bytes());
            let pad = (BLOCK - body.len() % BLOCK) % BLOCK;
            out.resize(out.len() + pad, 0);
        }
    }
    out.resize(out.len() + 2 * BLOCK, 0);
    Ok(Value::String(Rc::new(
        String::from_utf8_lossy(&out).into_owned(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(text: &str) -> Value {
        Value::String(Rc::new(text.to_string()))
    }

    fn text(value: Value) -> String {
        match value {
            Value::String(s) => s.to_string(),
            _ => panic!("expected a String value"),
        }
    }

    #[test]
    fn parse_and_build_round_trip() {
        let entries = "a.txt|3|420|0|0|0||aaa;dir/|0|493|0|1|0||";
        let archive = text(native_tar_build(&[s(entries)]).expect("build"));
        let parsed = text(native_tar_parse(&[s(&archive)]).expect("parse"));
        assert!(parsed.contains("a.txt|3|420|0|0|0||aaa"), "{}", parsed);
        assert!(parsed.contains("dir/|0|493|0|1|0||"), "{}", parsed);
    }

    #[test]
    fn empty_archive_parses_to_no_entries() {
        assert_eq!(text(native_tar_parse(&[s("")]).expect("parse")), "");
    }

    #[test]
    fn non_string_input_is_rejected() {
        assert!(native_tar_parse(&[Value::Int(1)]).is_err());
        assert!(native_tar_build(&[Value::Int(1)]).is_err());
    }
}
