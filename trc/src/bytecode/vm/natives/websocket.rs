// Titrate Alpha 0.2 – bytecode virtual machine: WebSocket natives
// Precision in every step – richie-rich90454, 2026

use super::super::super::value::Value;
use base64::{engine::general_purpose, Engine as _};
use rand::RngCore;
use sha1::{Digest, Sha1};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const WS_TIMEOUT: Duration = Duration::from_secs(30);
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_HANDSHAKE_BYTES: usize = 64 * 1024;

thread_local! {
    static WS_STREAMS: RefCell<HashMap<String, TcpStream>> = RefCell::new(HashMap::new());
}

/// Split `ws://host[:port][/path]` into (host, port, path). TLS is not offered.
fn parse_ws_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = match url.strip_prefix("ws://") {
        Some(rest) => rest,
        None if url.starts_with("wss://") => {
            return Err("Ws_connect: wss:// (TLS) is not supported".to_string())
        }
        None => {
            return Err(format!(
                "Ws_connect: invalid URL '{}' (expected ws://host[:port][/path])",
                url
            ))
        }
    };
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if host_port.is_empty() {
        return Err(format!("Ws_connect: URL '{}' has no host", url));
    }
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => {
            (host.to_string(), port.parse::<u16>().unwrap())
        }
        _ => (host_port.to_string(), 80u16),
    };
    Ok((host, port, path.to_string()))
}

/// Random 16-byte nonce, base64 encoded, for `Sec-WebSocket-Key`.
fn generate_key() -> String {
    let mut nonce = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut nonce);
    general_purpose::STANDARD.encode(nonce)
}

/// The `Sec-WebSocket-Accept` value a server must echo for `key`.
fn accept_key(key: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(key.as_bytes());
    hasher.update(WS_GUID.as_bytes());
    general_purpose::STANDARD.encode(hasher.finalize())
}

/// Encode one frame. `mask_key` is the 4-byte masking key for client frames.
fn encode_frame(opcode: u8, payload: &[u8], fin: bool, mask_key: Option<[u8; 4]>) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(if fin { 0x80 | (opcode & 0x0F) } else { opcode & 0x0F });
    let mask_bit = if mask_key.is_some() { 0x80 } else { 0 };
    match payload.len() {
        len if len < 126 => frame.push(mask_bit | len as u8),
        len if len <= u16::MAX as usize => {
            frame.push(mask_bit | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        }
        len => {
            frame.push(mask_bit | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
    }
    match mask_key {
        Some(key) => {
            frame.extend_from_slice(&key);
            frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
        }
        None => frame.extend_from_slice(payload),
    }
    frame
}

fn connect_stream(host: &str, port: u16) -> Result<TcpStream, String> {
    let addr = format!("{}:{}", host, port);
    let mut last_error = None;
    for target in addr
        .to_socket_addrs()
        .map_err(|e| format!("Ws_connect: failed to resolve '{}': {}", addr, e))?
    {
        match TcpStream::connect_timeout(&target, WS_TIMEOUT) {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(WS_TIMEOUT));
                let _ = stream.set_write_timeout(Some(WS_TIMEOUT));
                return Ok(stream);
            }
            Err(e) => last_error = Some(e),
        }
    }
    Err(format!(
        "Ws_connect: connection to {} failed: {}",
        addr,
        last_error
            .map(|e| e.to_string())
            .unwrap_or_else(|| "no addresses".to_string())
    ))
}

/// Read the HTTP upgrade response one byte at a time so no frame bytes that
/// follow the header block are consumed.
fn read_handshake_response(stream: &mut TcpStream) -> Result<String, String> {
    let mut response = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream
            .read_exact(&mut byte)
            .map_err(|e| format!("Ws_connect: reading handshake response failed: {}", e))?;
        response.push(byte[0]);
        if response.ends_with(b"\r\n\r\n") {
            break;
        }
        if response.len() > MAX_HANDSHAKE_BYTES {
            return Err(format!(
                "Ws_connect: handshake response exceeds {} bytes",
                MAX_HANDSHAKE_BYTES
            ));
        }
    }
    String::from_utf8(response).map_err(|e| format!("Ws_connect: invalid handshake response: {}", e))
}

fn header_value<'a>(response: &'a str, name: &str) -> Option<&'a str> {
    response.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.trim().eq_ignore_ascii_case(name) {
            Some(value.trim())
        } else {
            None
        }
    })
}

fn arg_string<'a>(args: &'a [Value], index: usize, what: &str, name: &str) -> Result<&'a str, String> {
    match args.get(index) {
        Some(Value::String(s)) => Ok(s.as_str()),
        Some(_) => Err(format!("{}: expected String {}", what, name)),
        None => Err(format!("{}: missing argument {} ({})", what, index + 1, name)),
    }
}

pub(crate) fn native_ws_connect(args: &[Value]) -> Result<Value, String> {
    let url = arg_string(args, 0, "Ws_connect", "url")?;
    let (host, port, path) = parse_ws_url(url)?;
    let mut stream = connect_stream(&host, port)?;

    let key = generate_key();
    let host_header = if port == 80 {
        host.clone()
    } else {
        format!("{}:{}", host, port)
    };
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
        path, host_header, key
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("Ws_connect: sending handshake failed: {}", e))?;

    let response = read_handshake_response(&mut stream)?;
    let status_line = response.lines().next().unwrap_or("");
    if !status_line.contains(" 101 ") {
        return Err(format!("Ws_connect: server rejected upgrade: {}", status_line.trim()));
    }
    let expected = accept_key(&key);
    match header_value(&response, "sec-websocket-accept") {
        Some(actual) if actual == expected => {}
        Some(actual) => {
            return Err(format!(
                "Ws_connect: invalid Sec-WebSocket-Accept '{}' (expected '{}')",
                actual, expected
            ))
        }
        None => return Err("Ws_connect: response is missing Sec-WebSocket-Accept".to_string()),
    }

    WS_STREAMS.with(|streams| streams.borrow_mut().insert(url.to_string(), stream));
    Ok(Value::Bool(true))
}

fn write_frame(url: &str, what: &str, opcode: u8, payload: &[u8], fin: bool) -> Result<Value, String> {
    let mut mask_key = [0u8; 4];
    rand::thread_rng().fill_bytes(&mut mask_key);
    // Clients must mask (RFC 6455 §5.3), so every frame we send is masked.
    let frame = encode_frame(opcode, payload, fin, Some(mask_key));
    WS_STREAMS.with(|streams| {
        let mut streams = streams.borrow_mut();
        match streams.get_mut(url) {
            Some(stream) => {
                stream
                    .write_all(&frame)
                    .map_err(|e| format!("{}: send failed: {}", what, e))?;
                Ok(Value::Void)
            }
            None => Err(format!("{}: no open WebSocket connection for '{}'", what, url)),
        }
    })
}

pub(crate) fn native_ws_send(args: &[Value]) -> Result<Value, String> {
    let url = arg_string(args, 0, "Ws_send", "url")?;
    let message = arg_string(args, 1, "Ws_send", "message")?;
    write_frame(url, "Ws_send", 0x1, message.as_bytes(), true)
}

pub(crate) fn native_ws_send_frame(args: &[Value]) -> Result<Value, String> {
    let url = arg_string(args, 0, "Ws_sendFrame", "url")?;
    let opcode = match args.get(1) {
        Some(v) => v.to_i64().unwrap_or(-1),
        None => return Err("Ws_sendFrame: missing argument 2 (opcode)".to_string()),
    };
    if !(0..=0xF).contains(&opcode) {
        return Err(format!("Ws_sendFrame: invalid opcode {}", opcode));
    }
    let payload = arg_string(args, 2, "Ws_sendFrame", "payload")?;
    let fin = match args.get(3) {
        Some(Value::Bool(b)) => *b,
        Some(v) => v.to_i64().unwrap_or(1) != 0,
        None => true,
    };
    // Argument 5 (masked) is accepted for API compatibility: client frames are
    // always masked, so it cannot disable masking.
    write_frame(url, "Ws_sendFrame", opcode as u8, payload.as_bytes(), fin)
}

pub(crate) fn native_ws_close(args: &[Value]) -> Result<Value, String> {
    let url = arg_string(args, 0, "Ws_close", "url")?;
    WS_STREAMS.with(|streams| streams.borrow_mut().remove(url));
    Ok(Value::Void)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    fn masked_frame(opcode: u8, payload: &[u8], fin: bool, key: [u8; 4]) -> Vec<u8> {
        encode_frame(opcode, payload, fin, Some(key))
    }

    #[test]
    fn rfc6455_masked_hello_matches_example() {
        // RFC 6455 §5.7: a single-frame masked text "Hello".
        let frame = masked_frame(0x1, b"Hello", true, [0x37, 0xfa, 0x21, 0x3d]);
        assert_eq!(
            frame,
            vec![0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58]
        );
    }

    #[test]
    fn unmasked_short_frame_has_no_mask_bit() {
        let frame = encode_frame(0x2, b"abc", true, None);
        assert_eq!(frame, vec![0x82, 0x03, b'a', b'b', b'c']);
    }

    #[test]
    fn extended_16_bit_length() {
        let payload = vec![0u8; 200];
        let frame = encode_frame(0x2, &payload, true, None);
        assert_eq!(&frame[..4], &[0x82, 126, 0x00, 0xC8]);
        assert_eq!(frame.len(), 4 + 200);
    }

    #[test]
    fn extended_64_bit_length() {
        let payload = vec![0u8; 65536];
        let frame = encode_frame(0x2, &payload, false, None);
        assert_eq!(frame[0], 0x02); // FIN clear
        assert_eq!(frame[1], 127);
        assert_eq!(&frame[2..10], &65536u64.to_be_bytes());
        assert_eq!(frame.len(), 10 + 65536);
    }

    #[test]
    fn length_boundaries_126_use_16_bit_header() {
        assert_eq!(encode_frame(0x1, &[0u8; 125], true, None)[1], 125);
        assert_eq!(encode_frame(0x1, &[0u8; 126], true, None)[1], 126);
    }

    #[test]
    fn masking_round_trips_payload() {
        let key = [0x01, 0x02, 0x03, 0x04];
        let frame = masked_frame(0x1, b"abcd", true, key);
        assert_eq!(frame[1] & 0x80, 0x80);
        let unmasked: Vec<u8> = frame[6..]
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ key[i % 4])
            .collect();
        assert_eq!(unmasked, b"abcd");
    }

    #[test]
    fn generated_key_is_16_bytes_base64() {
        let key = generate_key();
        assert_eq!(general_purpose::STANDARD.decode(&key).unwrap().len(), 16);
        assert_ne!(generate_key(), generate_key());
    }

    #[test]
    fn accept_key_matches_rfc_example() {
        // RFC 6455 §1.3.
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn ws_url_parsing() {
        assert_eq!(
            parse_ws_url("ws://example.com/chat").unwrap(),
            ("example.com".to_string(), 80, "/chat".to_string())
        );
        assert_eq!(
            parse_ws_url("ws://example.com:9000/a/b?c=1").unwrap(),
            ("example.com".to_string(), 9000, "/a/b?c=1".to_string())
        );
        assert_eq!(
            parse_ws_url("ws://example.com").unwrap(),
            ("example.com".to_string(), 80, "/".to_string())
        );
        assert!(parse_ws_url("wss://example.com").is_err());
        assert!(parse_ws_url("http://example.com").is_err());
        assert!(parse_ws_url("ws://").is_err());
    }

    #[test]
    fn sending_on_unknown_url_is_an_error() {
        let url = Value::String(Rc::new("ws://unregistered.invalid/".to_string()));
        let msg = Value::String(Rc::new("hi".to_string()));
        assert!(native_ws_send(&[url.clone(), msg]).is_err());
        assert!(native_ws_close(&[url]).is_ok());
    }
}
