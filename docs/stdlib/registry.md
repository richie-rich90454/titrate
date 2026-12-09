# Registry

`Registry<T>` is a named, prefix-qualified service registry.

```titrate
import tt::platform::Registry;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `Registry.init` | `init(prefix: string)` | Create an empty registry |
| `Registry.register` | `register(name: string, value: T): bool` | Add an entry; `false` if the name exists |
| `Registry.lookup` | `lookup(name: string): T` | Entry value, or `null` |
| `Registry.unregister` | `unregister(name: string): bool` | Remove an entry |
| `Registry.has` | `has(name: string): bool` | Whether a name is registered |
| `Registry.size` | `size(): int` | Number of entries |
| `Registry.qualifiedName` | `qualifiedName(name: string): string` | `prefix + "." + name` |
| `Registry.names` | `names(): ArrayList<string>` | All registered names |
| `Registry.clear` | `clear(): void` | Remove everything |

Public field: `prefix: string`.

## Example

```titrate
let r: Registry<int> = new Registry<int>("app");
io::println(Boolean.toString(r.register("a", 1))); // true
io::println(Boolean.toString(r.register("a", 2))); // false
io::println(Integer.toString(r.lookup("a")));      // 1
io::println(r.qualifiedName("a"));                 // "app.a"
```

## Notes

- Registration refuses duplicate names; the first value wins.
- `lookup` returns `null` for a missing name, so the element type must be nullable at that call site.
