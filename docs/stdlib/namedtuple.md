# namedtuple

`tt.util.namedTuple` is a small record type with field access by name, similar to Python's `namedtuple`.

```titrate
import tt.util.namedTuple;
```

## API

| Signature | Description |
|-----------|-------------|
| `new namedTuple(fieldNames: ArrayList<string>, values: ArrayList<Variant>)` | Build from names and values; missing values become `null`. |
| `get(fieldName: string): Variant` | Value for a field. |
| `set(fieldName: string, value: Variant): void` | Update an existing field (no-op if absent). |
| `getByIndex(index: int): Variant` | Value at a positional index. |
| `setByIndex(index: int, value: Variant): void` | Set value at a positional index. |
| `fieldNames(): ArrayList<string>` | Copy of the field names. |
| `values(): ArrayList<Variant>` | Values in field order. |
| `size(): int` | Number of fields. |
| `hasField(fieldName: string): bool` | Whether the field exists. |
| `equals(other: namedTuple): bool` | Field-by-field equality. |
| `clone(): namedTuple` | Copy. |
| `asMap(): HashMap<string, Variant>` | Field map. |
| `asList(): ArrayList<Variant>` | Values as a list. |
| `replace(field: string, value: Variant): namedTuple` | New tuple with one field changed. |
| `toString(): string` | `(name=value, ...)`. |

## Example

```titrate
import tt.util.namedTuple;
import tt.util.ArrayList;

let names = new ArrayList<string>();
names.add("x"); names.add("y");
let values = new ArrayList<Variant>();
values.add(1); values.add(2);

let p = new namedTuple(names, values);
io::println(Integer.toString(p.get("x") as int)); // 1
let moved = p.replace("y", 9);
io::println(Integer.toString(moved.getByIndex(1) as int)); // 9
```

## Notes

- `set` only updates fields that already exist; `setByIndex` writes directly.
- `equals` compares values with `!=`, so it is shallow.
- The constructor is `fn namedTuple(...)`, not `init`.
