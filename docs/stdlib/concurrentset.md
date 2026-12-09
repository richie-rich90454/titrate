# concurrentset

The `tt.datastruct.ConcurrentSet` module provides `ConcurrentSet<E>`, a set that hands out snapshot copies instead of live internal views.

```titrate
import tt::datastruct::ConcurrentSet;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty set. |
| `add(value: E): bool` | Add a value; returns true if it was not already present. |
| `contains(value: E): bool` | Check membership. |
| `size(): int` | Number of elements. |
| `snapshot(): ArrayList<E>` | Copy of the current elements, safe to mutate while iterating. |

## Example

```titrate
let s: ConcurrentSet<string> = new ConcurrentSet<string>();
s.add("a");
s.add("b");
s.add("a");  // duplicate, ignored

let snap: ArrayList<string> = s.snapshot();  // [a, b]
snap.clear();
io::println(Integer.toString(s.size()));     // 2, snapshot was a copy
```

## Notes

- Thread-safety is by convention only: the set holds no internal lock, so guard a shared instance at the call site.
- `snapshot` returns a detached copy; changes to it do not affect the set.
