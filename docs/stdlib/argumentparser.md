# ArgumentParser

Python-style command-line parsing with option groups, mutually exclusive options and subcommands.

```titrate
import tt::argparse::ArgumentParser;
```

## API

| Signature | Description |
|---|---|
| `SUPPRESS(): string` | Sentinel used to hide an argument from help. |
| `ArgumentParser.init(name: string, description: string)` | Create a parser (see Notes). |
| `ArgumentParser.addArgument(name: string, typ: string, defaultValue: Variant, required: bool, help: string): void` | Register an option; `typ` is `"int"`, `"double"`, `"float"`, `"bool"` or `"string"`. |
| `ArgumentParser.addFlag(name: string, help: string): void` | Register a boolean flag. |
| `ArgumentParser.addArgumentGroup(title: string): ArgumentGroup` | Group options in help output. |
| `ArgumentParser.addMutuallyExclusiveGroup(required: bool): MutuallyExclusiveGroup` | Group where only one option may be supplied. |
| `ArgumentParser.addSubparsers(title: string, dest: string): Subparsers` | Enable subcommands. |
| `ArgumentParser.parseArgs(args: ArrayList<string>): HashMap<string, Variant>` | Parse argv. |
| `ArgumentParser.parseKnownArgs(args: ArrayList<string>): HashMap<string, Variant>` | Parse, storing unrecognized tokens under `"__remaining__"`. |
| `ArgumentParser.usage(): string` | One-line usage text. |
| `ArgumentParser.help(): string` | Full help text. |
| `ArgumentGroup.addArgument(name: string, typ: string, defaultValue: Variant, required: bool, help: string): void` | Same parameters as `ArgumentParser.addArgument`. |
| `MutuallyExclusiveGroup.addArgument(name: string, typ: string, defaultValue: Variant, required: bool, help: string): void` | Same parameters as `ArgumentParser.addArgument`. |
| `Subparsers.addParser(name: string, help: string): ArgumentParser` | Create a subcommand parser. |
| `Namespace.init()` | Empty attribute bag. |
| `Namespace.get(key: string): Variant` | Read an attribute. |
| `Namespace.set(key: string, value: Variant): void` | Write an attribute. |
| `Namespace.keys(): ArrayList<string>` | All attribute names. |
| `parseKnownArgs(parser: ArgumentParser, args: ArrayList<string>): ArrayList<Variant>` | Convenience wrapper returning `[namespace, remaining]`. |

## Example

```titrate
import tt::argparse::ArgumentParser;
import tt::util::ArrayList;

let parser: ArgumentParser = new ArgumentParser("demo", "demo parser");
parser.addArgument("--count", "int", 1, false, "number of runs");
parser.addFlag("--verbose", "print more");

let argv: ArrayList<string> = new ArrayList<string>();
argv.add("--count");
argv.add("3");
argv.add("--verbose");

let parsed: HashMap<string, Variant> = parser.parseArgs(argv);
io::println(Integer.toString(parsed.get("count") as int));      // 3
io::println(Boolean.toString(parsed.get("verbose") as bool));    // true
io::println(parser.usage());
```

## Notes

- `Argument.init`, `ArgumentGroup.init`, `MutuallyExclusiveGroup.init`, `Subparsers.init` and `ArgumentParser.init` are declared without `public`; existing docs still construct parsers with `new ArgumentParser(...)`.
- Named options must be registered with their full token (for example `"--count"`).
- Missing required arguments are stored as `null`; a mutually exclusive conflict resets all but the first group option to defaults.
- `parseArgs` ignores unknown tokens; `parseKnownArgs` collects them under `"__remaining__"`.
- Positional values fill the first registered argument that has no value yet.
