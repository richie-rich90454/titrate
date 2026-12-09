# userdict

`tt.util.UserDict` wraps a `HashMap<string, Variant>` so it is easy to subclass and customise dict-like behaviour.

```titrate
import tt.util.UserDict;
```

## API

| Signature | Description |
|-----------|-------------|
| `new UserDict()` | Wrap an empty map. |
| `initFromMap(map: HashMap<string, Variant>)` | Set the wrapped map. |
| `get(key: string): Variant` | Value for `key`, or `null`. |
| `set(key: string, value: Variant): void` | Set a key/value pair. |
| `remove(key: string): bool` | Remove a key; whether it was present. |
| `contains(key: string): bool` | Whether a key is present. |
| `keys(): ArrayList<string>` | All keys. |
| `values(): ArrayList<Variant>` | All values. |
| `size(): int` / `isEmpty(): bool` | Size and emptiness. |
| `clear(): void` | Remove everything. |
| `update(other: UserDict): void` | Copy entries from another dict. |
| `copy(): UserDict` | Shallow copy. |
| `getOrDefault(key: string, defaultValue: Variant): Variant` | Value or default. |
| `setDefault(key: string, defaultValue: Variant): Variant` | Insert default if absent; returns the value. |

## Example

```titrate
import tt.util.UserDict;

let d = new UserDict();
d.set("a", 1);
d.set("b", 2);
io::println(Integer.toString(d.getOrDefault("z", 0) as int)); // 0
io::println(Integer.toString(d.setDefault("z", 9) as int));    // 9
io::println(Integer.toString(d.size()));                       // 3
```

## Notes

- Keys are `string`; values are `Variant`.
- `data` is a public field.
- `setDefault` mutates the dict when the key is absent.
