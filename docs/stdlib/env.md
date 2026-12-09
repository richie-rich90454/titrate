# Env

In-memory environment-variable store. It never reads or mutates the process environment, so tests and programs stay deterministic.

```titrate
import tt::platform::Env;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `Env.init` | `init(scope: string)` | Create an empty store with a scope label |
| `Env.set` | `set(name: string, value: string): void` | Set a variable |
| `Env.get` | `get(name: string): string` | Value, or `""` if missing |
| `Env.getOrDefault` | `getOrDefault(name: string, fallback: string): string` | Value, or the fallback |
| `Env.has` | `has(name: string): bool` | Whether a variable exists |
| `Env.unset` | `unset(name: string): bool` | Remove a variable |
| `Env.names` | `names(): ArrayList<string>` | All variable names |
| `Env.size` | `size(): int` | Number of variables |
| `Env.applyDefaults` | `applyDefaults(defaults: Env): int` | Add missing keys from `defaults`; returns how many |
| `Env.join` | `join(name: string, suffix: string): string` | `get(name) + suffix` |

Public field: `scope: string`.

## Example

```titrate
let env: Env = new Env("test");
env.set("HOME", "/home");
io::println(env.get("HOME"));                       // "/home"
io::println(env.getOrDefault("MISSING", "fallback")); // "fallback"
io::println(env.join("HOME", "/user"));             // "/home/user"

let defaults: Env = new Env("defaults");
defaults.set("PATH", "/bin");
env.applyDefaults(defaults);                       // 1
```

## Notes

- `get` returns `""` for a missing name; use `getOrDefault` for a real fallback.
- `applyDefaults` never overwrites existing keys.
- For the real process environment use the OS-level APIs (`tt::os::EnvExt`).
