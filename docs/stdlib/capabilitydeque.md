# CapabilityDeque

A double-ended queue where each end is gated by its own token. Unlike a standard deque, a caller holding only the front token cannot touch the back (and vice versa); denied operations return false or null rather than throwing.

```titrate
import tt::datastruct::CapabilityDeque;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(frontToken: string, backToken: string)` | Create with the tokens for each end. |
| `addFront` | `addFront(value: E, token: string): bool` | Push to the front if the token matches. |
| `addBack` | `addBack(value: E, token: string): bool` | Push to the back if the token matches. |
| `removeFront` | `removeFront(token: string): E` | Pop the front, or null if denied/empty. |
| `removeBack` | `removeBack(token: string): E` | Pop the back, or null if denied/empty. |
| `get` | `get(index: int): E` | Read by index, or null when out of range. |
| `size` | `size(): int` | Number of elements. |

## Example

```titrate
let d: CapabilityDeque<string> = new CapabilityDeque<string>("front", "back");

d.addBack("x", "back");   // true
d.addFront("y", "front"); // true
d.addFront("z", "back");  // false: wrong token

io::println(d.get(0));            // y
io::println(d.removeFront("front")); // y
io::println(d.removeBack("back"));   // x
io::println(d.removeBack("front") == null ? "denied" : "ok"); // denied
```

## Notes

- Denied operations return `false` (add) or null (remove), never throw.
- `get` is not capability-gated; it exposes every element by index.
- Duplicate values are allowed.
- Removing from an empty deque returns null even with the correct token.
