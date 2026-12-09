# ConfigStore

String-to-string configuration map with defaults merging.

```titrate
import tt::platform::ConfigStore;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `ConfigStore.init` | `init(name: string)` | Create an empty store |
| `ConfigStore.set` | `set(key: string, value: string): void` | Set a key |
| `ConfigStore.get` | `get(key: string): string` | Value, or `""` if missing |
| `ConfigStore.getOrDefault` | `getOrDefault(key: string, fallback: string): string` | Value, or the fallback |
| `ConfigStore.contains` | `contains(key: string): bool` | Whether a key exists |
| `ConfigStore.remove` | `remove(key: string): bool` | Remove a key |
| `ConfigStore.merge` | `merge(other: ConfigStore): int` | Overlay `other`; returns newly added key count |
| `ConfigStore.keys` | `keys(): ArrayList<string>` | All keys |
| `ConfigStore.size` | `size(): int` | Number of keys |

Public field: `name: string`.

## Example

```titrate
let config: ConfigStore = new ConfigStore("app");
config.set("host", "localhost");

let defaults: ConfigStore = new ConfigStore("defaults");
defaults.set("host", "remote");
defaults.set("port", "8080");

let added: int = config.merge(defaults); // 1
io::println(config.get("host"));         // "remote"
io::println(config.get("port"));         // "8080"
```

## Notes

- `get` returns `""` for a missing key; use `getOrDefault` for a real fallback.
- `merge` overwrites existing keys with `other`'s values and returns only the number of keys that did not exist before.
