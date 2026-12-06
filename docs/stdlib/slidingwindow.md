# slidingwindow

The `tt.datastruct.SlidingWindow` module provides `SlidingWindow<E>`, a fixed-capacity FIFO window where adding past capacity evicts the oldest element.

```titrate
import tt::datastruct::SlidingWindow;
```

## API

| Signature | Description |
|---|---|
| `fn init(capacity: int)` | Create a window; a capacity below 1 is clamped to 1. |
| `add(value: E): E` | Append a value, returning the evicted oldest element or `null` when not yet full. |
| `capacity(): int` | The effective capacity. |
| `size(): int` | Current number of elements. |
| `isFull(): bool` | True when at capacity. |
| `isEmpty(): bool` | True when empty. |
| `oldest(): E` | Oldest element, or `null`. |
| `newest(): E` | Newest element, or `null`. |
| `at(index: int): E` | Element at `index`, or `null` if out of range. |
| `elements(): ArrayList<E>` | Copy of the current contents, oldest first. |
| `clear(): void` | Remove everything. |

## Example

```titrate
let w: SlidingWindow<int> = new SlidingWindow<int>(3);
w.add(1);
w.add(2);
w.add(3);
io::println(Boolean.toString(w.isFull()));  // true

io::println(Integer.toString(w.add(4)));    // 1, evicted
io::println(Integer.toString(w.oldest()));  // 2
io::println(Integer.toString(w.newest()));  // 4
io::println(Integer.toString(w.at(2)));     // 4
```

## Notes

- `add` returns `null` until the window is full; afterwards it returns the evicted value.
- `oldest`, `newest`, and `at` return `null` when there is nothing to read, so check `size()`/`isEmpty()` before using the value.
