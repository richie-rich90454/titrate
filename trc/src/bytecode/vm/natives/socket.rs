// Titrate Alpha 0.2 – bytecode virtual machine: socket natives (TCP + UDP)
// Precision in every step – richie-rich90454, 2026

use super::super::super::value::Value;
use super::NativeContext;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{LazyLock, Mutex as StdMutex};
use std::time::{Duration, Instant};

const DEFAULT_SOCKET_TIMEOUT: Duration = Duration::from_secs(30);
const ACCEPT_POLL_MS: u64 = 10;

fn connect_with_timeout(addr: &str, what: &str) -> Result<TcpStream, String> {
    let mut last_error = None;
    for target in addr
        .to_socket_addrs()
        .map_err(|e| format!("{}: failed to resolve '{}': {}", what, addr, e))?
    {
        match TcpStream::connect_timeout(&target, DEFAULT_SOCKET_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last_error = Some(e),
        }
    }
    Err(format!(
        "{}: failed to connect to '{}': {}",
        what,
        addr,
        last_error
            .map(|e| e.to_string())
            .unwrap_or_else(|| "no addresses".to_string())
    ))
}

fn accept_with_timeout(listener: &TcpListener, what: &str) -> Result<TcpStream, String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("{}: {}", what, e))?;
    let deadline = Instant::now() + DEFAULT_SOCKET_TIMEOUT;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = listener.set_nonblocking(false);
                stream
                    .set_read_timeout(Some(DEFAULT_SOCKET_TIMEOUT))
                    .map_err(|e| format!("{}: {}", what, e))?;
                stream
                    .set_write_timeout(Some(DEFAULT_SOCKET_TIMEOUT))
                    .map_err(|e| format!("{}: {}", what, e))?;
                return Ok(stream);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    let _ = listener.set_nonblocking(false);
                    return Err(format!("{}: timed out waiting for a connection", what));
                }
                std::thread::sleep(Duration::from_millis(ACCEPT_POLL_MS));
            }
            Err(e) => {
                let _ = listener.set_nonblocking(false);
                return Err(format!("{}: {}", what, e));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// TCP Socket handle
// ---------------------------------------------------------------------------

enum TcpHandle {
    Listener(TcpListener),
    Stream(TcpStream),
}

static TCP_REGISTRY: LazyLock<StdMutex<HashMap<i64, TcpHandle>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
static TCP_NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

pub(crate) fn native_socket_new(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    let handle = TCP_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    // Placeholder: actual socket created on connect/bind
    Ok(Value::Long(handle))
}

pub(crate) fn native_socket_connect(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Socket_connect: expected handle, host, port".to_string()),
    };
    let host = match args.get(1) {
        Some(Value::String(s)) => s.as_str().to_string(),
        _ => return Err("Socket_connect: expected a String host".to_string()),
    };
    let port = match args.get(2) {
        Some(Value::Long(p)) => *p,
        Some(Value::Int(p)) => *p as i64,
        _ => return Err("Socket_connect: expected an Int/Long port".to_string()),
    };
    let addr = format!("{}:{}", host, port);
    let stream = connect_with_timeout(&addr, "Socket_connect")?;
    stream
        .set_read_timeout(Some(DEFAULT_SOCKET_TIMEOUT))
        .map_err(|e| format!("Socket_connect: {}", e))?;
    stream
        .set_write_timeout(Some(DEFAULT_SOCKET_TIMEOUT))
        .map_err(|e| format!("Socket_connect: {}", e))?;
    let mut registry = super::lock_registry(&TCP_REGISTRY)?;
    registry.insert(handle, TcpHandle::Stream(stream));
    Ok(Value::Null)
}

pub(crate) fn native_socket_bind(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Socket_bind: expected handle, host, port".to_string()),
    };
    let host = match args.get(1) {
        Some(Value::String(s)) => s.as_str().to_string(),
        _ => return Err("Socket_bind: expected a String host".to_string()),
    };
    let port = match args.get(2) {
        Some(Value::Long(p)) => *p,
        Some(Value::Int(p)) => *p as i64,
        _ => return Err("Socket_bind: expected an Int/Long port".to_string()),
    };
    let addr = format!("{}:{}", host, port);
    let listener = TcpListener::bind(&addr)
        .map_err(|e| format!("Socket_bind: {}", e))?;
    let mut registry = super::lock_registry(&TCP_REGISTRY)?;
    registry.insert(handle, TcpHandle::Listener(listener));
    Ok(Value::Null)
}

pub(crate) fn native_socket_listen(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Socket_listen: expected handle and backlog".to_string()),
    };
    let mut registry = super::lock_registry(&TCP_REGISTRY)?;
    let tcp_handle = registry
        .get_mut(&handle)
        .ok_or_else(|| "Socket_listen: invalid handle".to_string())?;
    match tcp_handle {
        TcpHandle::Listener(listener) => {
            listener
                .set_nonblocking(false)
                .map_err(|e| format!("Socket_listen: {}", e))?;
            Ok(Value::Null)
        }
        TcpHandle::Stream(_) => Err("Socket_listen: handle is not a listener".to_string()),
    }
}

pub(crate) fn native_socket_accept(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Socket_accept: expected an Int/Long handle".to_string()),
    };
    // Clone the listener before releasing the lock to avoid holding mutex during blocking accept()
    let cloned_listener = {
        let registry = super::lock_registry(&TCP_REGISTRY)?;
        let tcp_handle = registry
            .get(&handle)
            .ok_or_else(|| "Socket_accept: invalid handle".to_string())?;
        match tcp_handle {
            TcpHandle::Listener(listener) => listener
                .try_clone()
                .map_err(|e| format!("Socket_accept: failed to clone listener: {}", e))?,
            TcpHandle::Stream(_) => return Err("Socket_accept: handle is not a listener".to_string()),
        }
    };
    // Accept with a deadline on the cloned listener (mutex is released).
    let stream = accept_with_timeout(&cloned_listener, "Socket_accept")?;
    let client_handle = TCP_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    let mut registry = super::lock_registry(&TCP_REGISTRY)?;
    registry.insert(client_handle, TcpHandle::Stream(stream));
    Ok(Value::Long(client_handle))
}

pub(crate) fn native_socket_send(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Socket_send: expected handle and data".to_string()),
    };
    let data = match args.get(1) {
        Some(Value::String(s)) => s.as_bytes().to_vec(),
        _ => return Err("Socket_send: expected a String data argument".to_string()),
    };
    let mut registry = super::lock_registry(&TCP_REGISTRY)?;
    let tcp_handle = registry
        .get_mut(&handle)
        .ok_or_else(|| "Socket_send: invalid handle".to_string())?;
    match tcp_handle {
        TcpHandle::Stream(stream) => {
            let written = stream
                .write(&data)
                .map_err(|e| format!("Socket_send: {}", e))?;
            Ok(Value::Long(written as i64))
        }
        TcpHandle::Listener(_) => Err("Socket_send: handle is not a stream".to_string()),
    }
}

pub(crate) fn native_socket_recv_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Socket_recv: expected handle and bufsize".to_string()),
    };
    let bufsize = match args.get(1) {
        Some(Value::Long(n)) => *n,
        Some(Value::Int(n)) => *n as i64,
        _ => return Err("Socket_recv: expected an Int/Long buffer size".to_string()),
    };
    let bufsize = super::checked_len_ctx(ctx,bufsize, "Socket_recv")?;
    let mut buf = vec![0u8; bufsize];
    let mut registry = super::lock_registry(&TCP_REGISTRY)?;
    let tcp_handle = registry
        .get_mut(&handle)
        .ok_or_else(|| "Socket_recv: invalid handle".to_string())?;
    match tcp_handle {
        TcpHandle::Stream(stream) => {
            let n = stream
                .read(&mut buf)
                .map_err(|e| format!("Socket_recv: {}", e))?;
            let s = String::from_utf8_lossy(&buf[..n]).to_string();
            Ok(Value::String(std::rc::Rc::new(s)))
        }
        TcpHandle::Listener(_) => Err("Socket_recv: handle is not a stream".to_string()),
    }
}

pub(crate) fn native_socket_close(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Socket_close: expected an Int/Long handle".to_string()),
    };
    let mut registry = super::lock_registry(&TCP_REGISTRY)?;
    // Tolerate invalid/uninitialized handles as no-ops so that closing a
    // fresh Socket (handle = -1) or re-closing a closed Socket does not raise.
    if registry.remove(&handle).is_none() {
        return Ok(Value::Null);
    }
    Ok(Value::Null)
}

pub(crate) fn native_socket_set_timeout(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Socket_setTimeout: expected handle and ms".to_string()),
    };
    let ms = match args.get(1) {
        Some(Value::Long(ms)) => *ms,
        Some(Value::Int(ms)) => *ms as i64,
        _ => return Err("Socket_setTimeout: expected an Int/Long timeout".to_string()),
    };
    let ms = u64::try_from(ms)
        .map_err(|_| format!("Socket_setTimeout: negative timeout {}", ms))?;
    let duration = Some(Duration::from_millis(ms));
    let mut registry = super::lock_registry(&TCP_REGISTRY)?;
    // Tolerate invalid handles as no-ops to match the close() behavior and
    // allow option setters to be exercised on uninitialized sockets.
    let tcp_handle = match registry.get_mut(&handle) {
        Some(h) => h,
        None => return Ok(Value::Null),
    };
    match tcp_handle {
        TcpHandle::Stream(stream) => {
            stream
                .set_read_timeout(duration)
                .map_err(|e| format!("Socket_setTimeout: {}", e))?;
            stream
                .set_write_timeout(duration)
                .map_err(|e| format!("Socket_setTimeout: {}", e))?;
            Ok(Value::Null)
        }
        TcpHandle::Listener(listener) => {
            // For listeners, there's no direct timeout; ignore
            let _ = listener;
            Ok(Value::Null)
        }
    }
}

pub(crate) fn native_socket_set_no_delay(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Socket_setNoDelay: expected handle and flag".to_string()),
    };
    let flag = match args.get(1) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Long(v)) => *v != 0,
        Some(Value::Int(v)) => *v != 0,
        _ => return Err("Socket_setNoDelay: expected a Bool flag".to_string()),
    };
    let mut registry = super::lock_registry(&TCP_REGISTRY)?;
    // Tolerate invalid handles as no-ops to match the close() behavior and
    // allow option setters to be exercised on uninitialized sockets.
    let tcp_handle = match registry.get_mut(&handle) {
        Some(h) => h,
        None => return Ok(Value::Null),
    };
    match tcp_handle {
        TcpHandle::Stream(stream) => {
            stream
                .set_nodelay(flag)
                .map_err(|e| format!("Socket_setNoDelay: {}", e))?;
            Ok(Value::Null)
        }
        TcpHandle::Listener(_) => Err("Socket_setNoDelay: handle is not a stream".to_string()),
    }
}

// ---------------------------------------------------------------------------
// UDP Socket handle
// ---------------------------------------------------------------------------

struct UdpHandle {
    socket: UdpSocket,
    last_sender_host: String,
    last_sender_port: u16,
}

static UDP_REGISTRY: LazyLock<StdMutex<HashMap<i64, UdpHandle>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
static UDP_NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

pub(crate) fn native_udp_socket_new(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    let handle = UDP_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    // Placeholder: actual socket created on bind
    Ok(Value::Long(handle))
}

pub(crate) fn native_udp_socket_bind(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("UdpSocket_bind: expected handle, host, port".to_string()),
    };
    let host = match args.get(1) {
        Some(Value::String(s)) => s.as_str().to_string(),
        _ => return Err("UdpSocket_bind: expected a String host".to_string()),
    };
    let port = match args.get(2) {
        Some(Value::Long(p)) => *p,
        Some(Value::Int(p)) => *p as i64,
        _ => return Err("UdpSocket_bind: expected an Int/Long port".to_string()),
    };
    let addr = format!("{}:{}", host, port);
    let socket = UdpSocket::bind(&addr)
        .map_err(|e| format!("UdpSocket_bind: {}", e))?;
    let udp_handle = UdpHandle {
        socket,
        last_sender_host: String::new(),
        last_sender_port: 0,
    };
    let mut registry = super::lock_registry(&UDP_REGISTRY)?;
    registry.insert(handle, udp_handle);
    Ok(Value::Null)
}

/// Send one UDP datagram to `host:port` without keeping a socket open.
/// Signature: Udp_send(host: string, port: int, data: string): int
pub(crate) fn native_udp_send(args: &[Value]) -> Result<Value, String> {
    if args.len() < 3 {
        return Err("Udp_send: expected host, port, data".to_string());
    }
    let host = match &args[0] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("Udp_send: expected a String host".to_string()),
    };
    let port = args[1]
        .to_i64()
        .ok_or_else(|| "Udp_send: expected an Int/Long port".to_string())?;
    let data = match &args[2] {
        Value::String(s) => s.as_bytes().to_vec(),
        other => other.display_string().into_bytes(),
    };
    let socket = UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| format!("Udp_send: bind failed: {}", e))?;
    let addr = format!("{}:{}", host, port);
    let sent = socket
        .send_to(&data, &addr)
        .map_err(|e| format!("Udp_send: {}", e))?;
    Ok(Value::Int(sent as i32))
}

pub(crate) fn native_udp_socket_send_to(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("UdpSocket_sendTo: expected handle, data, host, port".to_string()),
    };
    let data = match args.get(1) {
        Some(Value::String(s)) => s.as_bytes().to_vec(),
        _ => return Err("UdpSocket_sendTo: expected a String data argument".to_string()),
    };
    let host = match args.get(2) {
        Some(Value::String(s)) => s.as_str().to_string(),
        _ => return Err("UdpSocket_sendTo: expected a String host".to_string()),
    };
    let port = match args.get(3) {
        Some(Value::Long(p)) => *p,
        Some(Value::Int(p)) => *p as i64,
        _ => return Err("UdpSocket_sendTo: expected an Int/Long port".to_string()),
    };
    let addr = format!("{}:{}", host, port);
    let mut registry = super::lock_registry(&UDP_REGISTRY)?;
    let udp_handle = registry
        .get_mut(&handle)
        .ok_or_else(|| "UdpSocket_sendTo: invalid handle".to_string())?;
    let sent = udp_handle
        .socket
        .send_to(&data, &addr)
        .map_err(|e| format!("UdpSocket_sendTo: {}", e))?;
    Ok(Value::Long(sent as i64))
}

pub(crate) fn native_udp_socket_recv_from_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("UdpSocket_recvFrom: expected handle and bufsize".to_string()),
    };
    let bufsize = match args.get(1) {
        Some(Value::Long(n)) => *n,
        Some(Value::Int(n)) => *n as i64,
        _ => return Err("UdpSocket_recvFrom: expected an Int/Long buffer size".to_string()),
    };
    let bufsize = super::checked_len_ctx(ctx,bufsize, "UdpSocket_recvFrom")?;
    let mut buf = vec![0u8; bufsize];
    let mut registry = super::lock_registry(&UDP_REGISTRY)?;
    let udp_handle = registry
        .get_mut(&handle)
        .ok_or_else(|| "UdpSocket_recvFrom: invalid handle".to_string())?;
    let (n, sender) = udp_handle
        .socket
        .recv_from(&mut buf)
        .map_err(|e| format!("UdpSocket_recvFrom: {}", e))?;
    let s = String::from_utf8_lossy(&buf[..n]).to_string();
    udp_handle.last_sender_host = sender.ip().to_string();
    udp_handle.last_sender_port = sender.port();
    Ok(Value::String(std::rc::Rc::new(s)))
}

pub(crate) fn native_udp_socket_close(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("UdpSocket_close: expected an Int/Long handle".to_string()),
    };
    let mut registry = super::lock_registry(&UDP_REGISTRY)?;
    // Tolerate invalid/uninitialized handles as no-ops so that closing a
    // fresh UdpSocket (handle = -1) or re-closing a closed socket does not
    // raise.
    if registry.remove(&handle).is_none() {
        return Ok(Value::Null);
    }
    Ok(Value::Null)
}

pub(crate) fn native_udp_socket_set_timeout(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("UdpSocket_setTimeout: expected handle and ms".to_string()),
    };
    let ms = match args.get(1) {
        Some(Value::Long(ms)) => *ms,
        Some(Value::Int(ms)) => *ms as i64,
        _ => return Err("UdpSocket_setTimeout: expected an Int/Long timeout".to_string()),
    };
    let ms = u64::try_from(ms)
        .map_err(|_| format!("UdpSocket_setTimeout: negative timeout {}", ms))?;
    let duration = Some(Duration::from_millis(ms));
    let mut registry = super::lock_registry(&UDP_REGISTRY)?;
    // Tolerate invalid handles as no-ops to allow setTimeout to be exercised
    // on uninitialized sockets.
    let udp_handle = match registry.get_mut(&handle) {
        Some(h) => h,
        None => return Ok(Value::Null),
    };
    udp_handle
        .socket
        .set_read_timeout(duration)
        .map_err(|e| format!("UdpSocket_setTimeout: {}", e))?;
    udp_handle
        .socket
        .set_write_timeout(duration)
        .map_err(|e| format!("UdpSocket_setTimeout: {}", e))?;
    Ok(Value::Null)
}

pub(crate) fn native_udp_socket_last_sender_host(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("UdpSocket_lastSenderHost: expected an Int/Long handle".to_string()),
    };
    let registry = super::lock_registry(&UDP_REGISTRY)?;
    let udp_handle = registry
        .get(&handle)
        .ok_or_else(|| "UdpSocket_lastSenderHost: invalid handle".to_string())?;
    Ok(Value::String(std::rc::Rc::new(udp_handle.last_sender_host.clone())))
}

pub(crate) fn native_udp_socket_last_sender_port(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("UdpSocket_lastSenderPort: expected an Int/Long handle".to_string()),
    };
    let registry = super::lock_registry(&UDP_REGISTRY)?;
    let udp_handle = registry
        .get(&handle)
        .ok_or_else(|| "UdpSocket_lastSenderPort: invalid handle".to_string())?;
    Ok(Value::Long(udp_handle.last_sender_port as i64))
}

// ---------------------------------------------------------------------------
// DNS resolution
// ---------------------------------------------------------------------------

pub(crate) fn native_socket_get_addr_info(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("Socket_getAddrInfo: expected 2 arguments (host, port)".to_string());
    }
    let host = match &args[0] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("Socket_getAddrInfo: expected String host".to_string()),
    };
    let port = match &args[1] {
        Value::Int(p) => *p as u16,
        Value::Long(p) => *p as u16,
        _ => return Err("Socket_getAddrInfo: expected Int port".to_string()),
    };

    use std::rc::Rc;
    let addr_str = format!("{}:{}", host, port);
    match addr_str.to_socket_addrs() {
        Ok(addrs) => {
            let results: Vec<String> = addrs
                .map(|a: std::net::SocketAddr| a.to_string())
                .collect();
            // Return all resolved addresses as a comma-separated string. On
            // resolution failure or empty result, return an empty string so
            // the wrapper can treat it uniformly with String.length checks.
            if results.is_empty() {
                Ok(Value::String(Rc::new("".to_string())))
            } else {
                Ok(Value::String(Rc::new(results.join(","))))
            }
        }
        Err(_) => Ok(Value::String(Rc::new("".to_string()))),
    }
}

// ---------------------------------------------------------------------------
// Convenience socket functions
// ---------------------------------------------------------------------------

pub(crate) fn native_socket_inet_pton(args: &[Value]) -> Result<Value, String> {
    let ip_str = match args.first() {
        Some(Value::String(s)) => s.as_str().to_string(),
        _ => return Err("Socket_inetPton: expected a String IP address".to_string()),
    };
    use std::net::IpAddr;
    use std::str::FromStr;
    match IpAddr::from_str(&ip_str) {
        Ok(IpAddr::V4(v4)) => {
            let octets = v4.octets();
            Ok(Value::String(std::rc::Rc::new(
                octets.iter().map(|&b| b as char).collect::<String>()
            )))
        }
        Ok(IpAddr::V6(v6)) => {
            let octets = v6.octets();
            Ok(Value::String(std::rc::Rc::new(
                octets.iter().map(|&b| b as char).collect::<String>()
            )))
        }
        Err(_) => Ok(Value::String(std::rc::Rc::new("".to_string()))),
    }
}

pub(crate) fn native_socket_inet_ntop(args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Socket_inetNtop: expected at least 1 argument (packed)".to_string());
    }
    // Two forms are supported:
    //   inetNtop(family, packed) — explicit family (2=AF_INET, 10=AF_INET6)
    //   inetNtop(packed)         — family auto-detected from packed length
    //                             (4 bytes -> IPv4, 16 bytes -> IPv6)
    let (family, packed) = if args.len() >= 2 {
        let f = match &args[0] {
            Value::Int(f) => *f,
            Value::Long(f) => *f as i32,
            _ => return Err("Socket_inetNtop: family must be an Int (2=AF_INET, 10=AF_INET6)".to_string()),
        };
        let p = match &args[1] {
            Value::String(s) => s.as_str().to_string(),
            _ => return Err("Socket_inetNtop: packed must be a String".to_string()),
        };
        (f, p)
    } else {
        let p = match &args[0] {
            Value::String(s) => s.as_str().to_string(),
            _ => return Err("Socket_inetNtop: packed must be a String".to_string()),
        };
        let bytes = p.as_bytes();
        let f = if bytes.len() >= 16 { 10 } else { 2 };
        (f, p)
    };
    use std::net::{Ipv4Addr, Ipv6Addr};
    match family {
        2 => {
            // AF_INET — need exactly 4 bytes
            let bytes = packed.as_bytes();
            if bytes.len() < 4 {
                return Ok(Value::String(std::rc::Rc::new("".to_string())));
            }
            let addr = Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]);
            Ok(Value::String(std::rc::Rc::new(addr.to_string())))
        }
        10 => {
            // AF_INET6 — need exactly 16 bytes
            let bytes = packed.as_bytes();
            if bytes.len() < 16 {
                return Ok(Value::String(std::rc::Rc::new("".to_string())));
            }
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&bytes[..16]);
            let addr = Ipv6Addr::from(octets);
            Ok(Value::String(std::rc::Rc::new(addr.to_string())))
        }
        _ => Err(format!("Socket_inetNtop: unsupported address family {}", family)),
    }
}

pub(crate) fn native_socket_create_connection(args: &[Value]) -> Result<Value, String> {
    // Create a client socket and connect to host:port
    if args.len() < 2 {
        return Err("Socket_createConnection: expected host and port".to_string());
    }
    let host = match &args[0] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("Socket_createConnection: host must be a String".to_string()),
    };
    let port = match &args[1] {
        Value::Int(p) => *p as u16,
        Value::Long(p) => *p as u16,
        _ => return Err("Socket_createConnection: port must be an Int".to_string()),
    };
    // Create socket and connect
    let handle = TCP_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    let addr = format!("{}:{}", host, port);
    let stream = connect_with_timeout(&addr, "Socket_createConnection")?;
    stream.set_nonblocking(false).ok();
    let _ = stream.set_read_timeout(Some(DEFAULT_SOCKET_TIMEOUT));
    let _ = stream.set_write_timeout(Some(DEFAULT_SOCKET_TIMEOUT));
    let mut registry = super::lock_registry(&TCP_REGISTRY)?;
    registry.insert(handle, TcpHandle::Stream(stream));
    Ok(Value::Long(handle))
}

pub(crate) fn native_socket_create_server(args: &[Value]) -> Result<Value, String> {
    // Create a server socket bound to host:port with backlog
    if args.len() < 3 {
        return Err("Socket_createServer: expected host, port, and backlog".to_string());
    }
    let host = match &args[0] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("Socket_createServer: host must be a String".to_string()),
    };
    let port = match &args[1] {
        Value::Int(p) => *p as u16,
        Value::Long(p) => *p as u16,
        _ => return Err("Socket_createServer: port must be an Int".to_string()),
    };
    let backlog = match &args[2] {
        Value::Int(b) => *b,
        Value::Long(b) => *b as i32,
        _ => return Err("Socket_createServer: backlog must be an Int".to_string()),
    };
    let addr = format!("{}:{}", host, port);
    let listener = TcpListener::bind(&addr)
        .map_err(|e| format!("Socket_createServer: {}", e))?;
    listener.set_nonblocking(false).ok();
    let handle = TCP_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    let mut registry = super::lock_registry(&TCP_REGISTRY)?;
    registry.insert(handle, TcpHandle::Listener(listener));
    let _ = backlog; // backlog is handled by the OS TCP stack
    Ok(Value::Long(handle))
}

pub(crate) fn native_socket_get_local_address(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::String(std::rc::Rc::new("127.0.0.1".to_string())))
}

pub(crate) fn native_socket_get_remote_address(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::String(std::rc::Rc::new("0.0.0.0".to_string())))
}

pub(crate) fn native_socket_get_local_port(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::Int(0))
}

pub(crate) fn native_socket_get_remote_port(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::Int(0))
}

pub(crate) fn native_socket_set_reuse_addr(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::Void)
}

pub(crate) fn native_socket_set_broadcast(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::Void)
}

pub(crate) fn native_socket_set_keep_alive(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::Void)
}

pub(crate) fn native_socket_set_linger(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::Void)
}

trusted_natives! {
    native_socket_recv => native_socket_recv_ctx,
    native_udp_socket_recv_from => native_udp_socket_recv_from_ctx,
}
