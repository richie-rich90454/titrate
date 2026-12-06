# BlockingDeque

A bounded double-ended queue. Blocking operations are emulated with waiter counters and precise `Result` errors instead of suspended threads: `offer*`/`poll*` are non-blocking, while `put*`/`take*` report when they would have blocked and increment the waiting counters.

```titrate
import tt::datastruct::BlockingDeque;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(capacity: int)` | Create; throws if capacity < 1. |
| `offerFirst` | `offerFirst(value: E): Result<bool, string>` | Add to the front, or `Err("DequeFull")`. |
| `offerLast` | `offerLast(value: E): Result<bool, string>` | Add to the back, or `Err("DequeFull")`. |
| `putFirst` | `putFirst(value: E): Result<bool, string>` | Blocking-style add to front. |
| `putLast` | `putLast(value: E): Result<bool, string>` | Blocking-style add to back. |
| `pollFirst` | `pollFirst(): Result<E, string>` | Remove front, or `Err("DequeEmpty")`. |
| `pollLast` | `pollLast(): Result<E, string>` | Remove back, or `Err("DequeEmpty")`. |
| `takeFirst` | `takeFirst(): Result<E, string>` | Blocking-style remove from front. |
| `takeLast` | `takeLast(): Result<E, string>` | Blocking-style remove from back. |
| `peekFirst` | `peekFirst(): Result<E, string>` | Inspect front. |
| `peekLast` | `peekLast(): Result<E, string>` | Inspect back. |
| `size` | `size(): int` | Item count. |
| `capacity` | `capacity(): int` | Maximum size. |
| `remainingCapacity` | `remainingCapacity(): int` | Space left. |
| `isFull` / `isEmpty` | `isFull(): bool` / `isEmpty(): bool` | State checks. |
| `waitingTakerCount` | `waitingTakerCount(): int` | Emulated waiting takers. |
| `waitingPutterCount` | `waitingPutterCount(): int` | Emulated waiting putters. |
| `clear` | `clear(): void` | Remove all items. |

## Example

```titrate
let d: BlockingDeque<int> = new BlockingDeque<int>(3);
d.offerLast(1);
d.offerLast(2);
d.offerFirst(0);

let first: Result<int, string> = d.pollFirst(); // Ok(0)
let last: Result<int, string> = d.pollLast();   // Ok(2)

io::println(Integer.toString(first.unwrap())); // 0
io::println(Integer.toString(d.size()));       // 1
```

## Notes

- Blocking is emulated, not real: `put*` returns `Err("DequeFull: blocking put cannot proceed")` and `take*` returns `Err("DequeEmpty: blocking take cannot proceed")` when they would block.
- `init` throws `"IllegalArgumentException: capacity must be >= 1"` for a non-positive capacity.
- Add real locking before sharing across threads.
