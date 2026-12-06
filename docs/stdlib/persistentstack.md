# persistentstack

The `tt.datastruct.PersistentStack` module provides `PersistentStack<E>`, an immutable LIFO stack where push and pop return new versions and retain the old ones.

```titrate
import tt::datastruct::PersistentStack;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty persistent stack. |
| `push(value: E): PersistentStack<E>` | Return a version with `value` on top. |
| `pop(): PersistentStack<E>` | Return a version without the top element; returns `this` if empty. |
| `peek(): E` | Top element, or `null` if empty. |
| `size(): int` | Number of elements. |

## Example

```titrate
let empty: PersistentStack<int> = new PersistentStack<int>();
let one: PersistentStack<int> = empty.push(1);
let many: PersistentStack<int> = one.push(2).push(3);

io::println(Integer.toString(many.peek()));  // 3

let rest: PersistentStack<int> = many.pop();
io::println(Integer.toString(rest.peek()));  // 2
io::println(Integer.toString(many.size()));  // 3, old version intact
```

## Notes

- Each operation copies the backing list, so `push` and `pop` are O(n).
- `peek()` returns `null` on an empty stack; `pop()` on an empty stack returns the same stack.
