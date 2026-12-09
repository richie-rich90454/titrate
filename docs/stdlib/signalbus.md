# SignalBus

In-memory topic fan-out. `publish` delivers a message to every current subscriber and records `"subscriber:message"` in an auditable log.

```titrate
import tt::platform::SignalBus;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `SignalBus.init` | `init(busName: string)` | Create an empty bus |
| `SignalBus.subscribe` | `subscribe(topic: string, subscriber: string): bool` | Add a subscriber; `false` if already present |
| `SignalBus.unsubscribe` | `unsubscribe(topic: string, subscriber: string): bool` | Remove a subscriber; `false` if absent |
| `SignalBus.publish` | `publish(topic: string, message: string): int` | Log a delivery per subscriber; returns the count |
| `SignalBus.subscriberCount` | `subscriberCount(topic: string): int` | Subscribers on a topic |
| `SignalBus.drainLog` | `drainLog(): ArrayList<string>` | Return and clear the delivery log |
| `SignalBus.clear` | `clear(): void` | Drop all channels and the log |

Public field: `busName: string`.

## Example

```titrate
let bus: SignalBus = new SignalBus("main");
bus.subscribe("t", "a");
bus.subscribe("t", "b");

let delivered: int = bus.publish("t", "hi"); // 2
let entries: ArrayList<string> = bus.drainLog(); // ["a:hi", "b:hi"]
```

## Notes

- `publish` does not invoke callbacks; it only records deliveries in the log.
- Publishing to an unknown topic returns `0`.
- Subscribers are stored per topic; unsubscribe only affects that topic.
