// Titrate Alpha 0.2 – bytecode virtual machine: channel natives
// Precision in every step – richie-rich90454, 2026
//
// Channels are backed by `std::sync::mpsc` and stored in a global registry so
// handles can be used from any task's VM. Values are converted to `SendValue`
// at the boundary, exactly like task arguments and results.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex as StdMutex};

use crate::bytecode::value::Value;

use super::task::{from_send_value, handle_arg, to_send_value, SendValue};

struct ChannelEntry {
    sender: Sender<SendValue>,
    /// The receiver is shared behind its own lock so a blocking receive never
    /// holds the registry lock (which would deadlock a concurrent send).
    receiver: Arc<StdMutex<Receiver<SendValue>>>,
}

static CHANNEL_REGISTRY: LazyLock<StdMutex<HashMap<i64, ChannelEntry>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
static CHANNEL_NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

/// Channel_new() -> long
///
/// Creates an unbounded channel and returns its handle. Both ends use the same
/// handle: Channel_send from one task, Channel_receive from another.
pub(crate) fn native_channel_new(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    let (sender, receiver) = mpsc::channel::<SendValue>();
    let handle = CHANNEL_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    let mut registry = super::lock_registry(&CHANNEL_REGISTRY)?;
    registry.insert(
        handle,
        ChannelEntry {
            sender,
            receiver: Arc::new(StdMutex::new(receiver)),
        },
    );
    Ok(Value::Long(handle))
}

/// Channel_send(handle: long, value) -> bool
///
/// Sends a Send-safe value. Returns false when the channel is closed.
pub(crate) fn native_channel_send(args: &[Value]) -> Result<Value, String> {
    let handle = handle_arg(args.first(), "Channel_send")?;
    let value = args
        .get(1)
        .ok_or_else(|| "Channel_send: missing value".to_string())?;
    let payload = to_send_value(value)?;
    let sender = {
        let registry = super::lock_registry(&CHANNEL_REGISTRY)?;
        match registry.get(&handle) {
            Some(entry) => entry.sender.clone(),
            None => return Ok(Value::Bool(false)),
        }
    };
    Ok(Value::Bool(sender.send(payload).is_ok()))
}

/// Channel_receive(handle: long) -> value
///
/// Blocks until a value arrives. Returns null when the channel is closed and
/// drained.
pub(crate) fn native_channel_receive(args: &[Value]) -> Result<Value, String> {
    let handle = handle_arg(args.first(), "Channel_receive")?;
    let receiver = {
        let registry = super::lock_registry(&CHANNEL_REGISTRY)?;
        match registry.get(&handle) {
            Some(entry) => entry.receiver.clone(),
            None => return Ok(Value::Null),
        }
    };
    let received = {
        let guard = receiver
            .lock()
            .map_err(|_| "Channel_receive: channel lock is poisoned".to_string())?;
        guard.recv()
    };
    match received {
        Ok(value) => Ok(from_send_value(&value)),
        Err(_) => Ok(Value::Null),
    }
}

/// Channel_close(handle: long) -> void
///
/// Drops both ends. A blocked receive wakes and returns null.
pub(crate) fn native_channel_close(args: &[Value]) -> Result<Value, String> {
    let handle = handle_arg(args.first(), "Channel_close")?;
    let mut registry = super::lock_registry(&CHANNEL_REGISTRY)?;
    registry.remove(&handle);
    Ok(Value::Null)
}
