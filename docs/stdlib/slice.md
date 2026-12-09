# slice

The `tt.util.Slice` module provides a single generic slicing helper that dispatches on the runtime type of its argument, mirroring Python's `obj[start:stop:step]`.

```titrate
import tt.util.Slice;
```

## API

| Signature | Description |
|-----------|-------------|
| `slice(obj: Variant, start: Variant, stop: Variant, step: Variant): Variant` | Slice a `string` or `ArrayList`. |

## Example

```titrate
import tt.util.Slice;
import tt.util.ArrayList;

let s = Slice.slice("abcdef", 1, 5, 1);   // "bcde"
io::println(s as string);

let list = new ArrayList<Variant>();
list.add(10); list.add(20); list.add(30); list.add(40);
let sub = Slice.slice(list, 0, 4, 2);     // [10, 30]
```

## Notes

- Supports `string` (via `String.slice`) and `ArrayList` (via `ArrayList.slice`).
- Any other type returns `null`.
- `start`, `stop` and `step` are `Variant` so callers can pass `null` for defaults, matching the underlying slice semantics.
