# envext

The `tt.os.EnvExt` module provides `EnvMap`, an in-memory environment-map abstraction over a `HashMap`, plus pure parsing and `${VAR}` expansion helpers. It does not read the real process environment.

```titrate
import tt::os.EnvExt;
```

## API

### EnvMap

| Signature | Description |
|---|---|
| `fn init()` | Create an empty environment. |
| `get(key: string): string` | Value or `""` when absent. |
| `getOrDefault(key: string, fallback: string): string` | Value or `fallback`. |
| `contains(key: string): bool` | Check for a key. |
| `set(key: string, value: string): void` | Assign a key. |
| `unset(key: string): void` | Remove a key. |
| `size(): int` | Number of entries. |
| `keys(): ArrayList<string>` | Sorted keys. |
| `expand(text: string): string` | Expand references against this environment. |
| `merge(other: EnvMap): void` | Copy all entries from `other`, overriding. |
| `clone(): EnvMap` | Independent copy. |
| `filterPrefix(prefix: string): HashMap<string, string>` | Entries whose key starts with `prefix`. |
| `toList(): ArrayList<string>` | `KEY=VALUE` lines, sorted by key. |

### Top-level helpers

| Signature | Description |
|---|---|
| `parseAssignment(line: string): (string, string)` | Split and trim one `KEY=VALUE` line; a line without `=` is a key with empty value. |
| `parseAssignments(lines: ArrayList<string>): EnvMap` | Parse many lines, skipping empty keys. |
| `parseText(text: string): EnvMap` | Parse a multi-line text block. |
| `expandVars(text: string, env: EnvMap): string` | Expand `${KEY}` and `$KEY`. |

## Example

```titrate
let env: EnvMap = parseText("NAME=world\nNUM=42\n");
io::println(env.get("NAME"));        // world
io::println(env.expand("hi $NAME")); // hi world

let (key, value) = parseAssignment(" FOO = bar ");
io::println(key + "=" + value);      // FOO=bar

env.set("EXTRA", "1");
let appKeys: HashMap<string, string> = env.filterPrefix("NAME");
io::println(Integer.toString(appKeys.size()));  // 1
```

## Notes

- This is a model only: no native `getenv` is called. Feed it your own key/value source.
- Unknown references expand to the empty string.
- A dangling `$` or unterminated `${` is kept verbatim.
