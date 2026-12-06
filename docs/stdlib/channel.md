# Channel

CSP-style message channels for passing `Variant` values. The module provides `BufferedChannel` (capacity-bounded, closable), `UnboundedChannel`, a simple `Channel` ring buffer, and a non-blocking `select` across buffered channels.

```titrate
import tt::concurrent::Channel;
import tt::util::ArrayList;
import tt::util::Pair;
```

## API

| Class / Function | Signature | Description |
|---|---|---|
| `BufferedChannel.init` | `init(capacity: int)` | Create a bounded channel. |
| `send` | `send(value: Variant): bool` | Enqueue; false when full or closed. |
| `trySend` | `trySend(value: Variant): bool` | Alias for `send`. |
| `receive` | `receive(): Variant` | Dequeue, or null when empty. |
| `receiveWait` | `receiveWait(timeoutMs: int): Variant` | Wait up to a timeout, or null. |
| `drain` | `drain(): ArrayList<Variant>` | Remove all buffered values. |
| `close` | `close(): void` | Close the channel. |
| `onClose` | `onClose(callback: fn(): void): void` | Register a close callback. |
| `select` | `select(channels: ArrayList<BufferedChannel>): Pair<int, Variant>` | Non-blocking select. |
| `Channel.init` | `init(capacity: int)` | Deterministic FIFO buffer. |
| `Channel.send` | `send(value: Variant): bool` | Append; false when full. |
| `Channel.receive` | `receive(): Variant` | Remove the oldest, or null. |
| `Channel.peek` | `peek(): Variant` | Read the oldest, or null. |

## Example

```titrate
let ch: Channel = new Channel(2);
ch.send("a");
ch.send("b");
io::println(Boolean.toString(ch.send("c"))); // false: full

io::println(ch.receive()); // a
io::println(Integer.toString(ch.size())); // 1
ch.clear();
io::println(Boolean.toString(ch.isEmpty())); // true
```

## Notes

- Values are `Variant`, so callers cast on receipt.
- `Channel` is single-threaded: send/receive never block.
- `BufferedChannel.receiveWait` polls with a 1 ms sleep until the timeout.
- `select` returns `(-1, null)` when every channel is empty.
