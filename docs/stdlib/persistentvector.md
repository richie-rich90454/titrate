# persistentvector

The `tt.datastruct.PersistentVector` module provides `PersistentVector<E>`, a copy-on-write indexed sequence where updates return a new version and preserve earlier ones.

```titrate
import tt::datastruct::PersistentVector;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty persistent vector. |
| `get(index: int): E` | Element at `index`, or `null` if out of range. |
| `set(index: int, value: E): PersistentVector<E>` | Return a version with `index` replaced; returns `this` if out of range. |
| `append(value: E): PersistentVector<E>` | Return a version with `value` at the end. |
| `size(): int` | Number of elements. |

## Example

```titrate
let empty: PersistentVector<int> = new PersistentVector<int>();
let one: PersistentVector<int> = empty.append(1);
let many: PersistentVector<int> = one.append(2).append(3);

io::println(Integer.toString(many.get(1)));  // 2

let changed: PersistentVector<int> = many.set(1, 9);
io::println(Integer.toString(changed.get(1)));  // 9
io::println(Integer.toString(many.get(1)));     // 2, old version intact
```

## Notes

- Each update copies the backing list, so `set` and `append` are O(n).
- `get` returns `null` for a negative or too-large index; `set` returns the same vector for an invalid index.
