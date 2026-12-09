# argsext

The `tt.os.ArgsExt` module provides `ArgParse` and pure command-line flag parsing. It tokenizes an `ArrayList<string>` into long/short options, boolean flags, and positional arguments without reading the process argv.

```titrate
import tt::os.ArgsExt;
```

## API

### ArgParse

| Signature | Description |
|---|---|
| `fn init()` | Create an empty result. |
| `hasOption(key: string): bool` | True when an option was parsed. |
| `getOption(key: string): string` | Option value, or `""`. |
| `getOptionOr(key: string, fallback: string): string` | Option value, or `fallback`. |
| `hasFlag(name: string): bool` | True when a flag was seen. |
| `getPositionals(): ArrayList<string>` | Positional arguments. |
| `getOptions(): HashMap<string, string>` | All options. |
| `getFlags(): ArrayList<string>` | All flags. |
| `clone(): ArgParse` | Independent copy. |

Fields `options`, `flags`, and `positionals` are public.

### Top-level helpers

| Signature | Description |
|---|---|
| `isOption(token: string): bool` | True when a token starts with `-` and is longer than one character. |
| `hasInlineValue(token: string): bool` | True when an option contains `=`. |
| `parseOptionToken(token: string): (string, string)` | Split an option into name and inline value. |
| `parse(argv: ArrayList<string>): ArgParse` | Tokenize an argument list. |
| `hasFlag(argv: ArrayList<string>, name: string): bool` | Convenience: parse then check a flag. |
| `valueOf(argv: ArrayList<string>, key: string, fallback: string): string` | Convenience: parse then read an option. |

## Example

```titrate
let argv: ArrayList<string> = new ArrayList<string>();
argv.add("prog");
argv.add("input.txt");
argv.add("--name=alice");
argv.add("--count");
argv.add("3");
argv.add("--verbose");

let p: ArgParse = parse(argv);
io::println(p.getOption("name"));      // alice
io::println(p.getOption("count"));     // 3
io::println(Boolean.toString(p.hasFlag("verbose")));  // true
io::println(Integer.toString(p.getPositionals().size())); // 2
```

## Notes

- An option consumes the next token as its value only when that token is not itself an option; otherwise it becomes a flag.
- `--key=value` and `-k=value` take the inline value directly.
- A lone `-` is treated as a positional argument.
- Repeated options keep the last value.
