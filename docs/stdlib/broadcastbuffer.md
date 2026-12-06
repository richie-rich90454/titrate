# BroadcastBuffer

A publish/subscribe buffer where each subscriber owns an independent cursor into the published stream. A subscriber that joins starts at the current end and sees only future messages; polling advances only that subscriber.

```titrate
import tt::datastruct::BroadcastBuffer;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init()` | Create an empty buffer. |
| `publish` | `publish(value: T): void` | Append a message to the stream. |
| `subscribe` | `subscribe(id: string): void` | Register a subscriber at the current end. |
| `unsubscribe` | `unsubscribe(id: string): bool` | Remove a subscriber; false if unknown. |
| `hasSubscriber` | `hasSubscriber(id: string): bool` | Membership check. |
| `subscriberCount` | `subscriberCount(): int` | Number of subscribers. |
| `cursor` | `cursor(id: string): int` | Next index for a subscriber, or -1. |
| `available` | `available(id: string): int` | Messages pending for a subscriber. |
| `poll` | `poll(id: string): T` | Next message (advancing cursor), or null. |
| `size` | `size(): int` | Total published messages. |
| `clear` | `clear(): void` | Drop the stream and reset all cursors to 0. |

## Example

```titrate
let buf: BroadcastBuffer<int> = new BroadcastBuffer<int>();
buf.subscribe("a");
buf.publish(1);
buf.publish(2);

io::println(Integer.toString(buf.poll("a"))); // 1
io::println(Integer.toString(buf.available("a"))); // 1
io::println(Integer.toString(buf.poll("a"))); // 2
io::println(Integer.toString(buf.poll("a"))); // null -> 0 when printed
```

## Notes

- Messages are retained forever until `clear()`; there is no retention limit.
- Single-threaded emulation only; add locking before sharing across threads.
- `clear()` keeps subscriptions but rewinds every cursor to zero.
