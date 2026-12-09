# ArgparseExt

Extended argument parsing built on the basic argparse surface. It adds named
argument groups, mutually exclusive groups, and subcommand dispatch on top of
`--key value`, `--flag`, and positional parsing.

```titrate
import tt::lang::ArgparseExt;
```

## API

| Type | Member | Signature | Description |
|------|--------|-----------|-------------|
| `ArgparseExt` | `init` | `init()` | Create a parser |
| `ArgparseExt` | `addArgument` | `addArgument(name: string, config: HashMap): void` | Register a top-level argument |
| `ArgparseExt` | `addGroup` | `addGroup(name: string): ArgumentGroup` | Create and register a group |
| `ArgparseExt` | `addMutuallyExclusiveGroup` | `addMutuallyExclusiveGroup(required: bool): MutuallyExclusiveGroup` | Create a mutually exclusive group |
| `ArgparseExt` | `addSubcommand` | `addSubcommand(name: string, description: string): SubcommandParser` | Register a subcommand |
| `ArgparseExt` | `parse` | `parse(args: ArrayList<string>): HashMap` | Parse strings into a result map |
| `ArgumentGroup` | `init` | `init(name: string)` | Create a named group |
| `ArgumentGroup` | `addArgument` | `addArgument(name: string, config: HashMap): void` | Add an argument to the group |
| `MutuallyExclusiveGroup` | `init` | `init(required: bool)` | Create a group |
| `MutuallyExclusiveGroup` | `addArgument` | `addArgument(name: string, config: HashMap): void` | Add an argument marked mutually exclusive |
| `SubcommandParser` | `init` | `init(name: string, description: string)` | Create a subcommand |
| `SubcommandParser` | `addSubcommand` | `addSubcommand(name: string, parser: ArgparseExt): void` | Attach a parser |
| top-level | `addSubparser` | `addSubparser(parser: ArgparseExt, name: string, help: string): ArgparseExt` | Add and return a subparser |

## Example

```titrate
import tt::lang::ArgparseExt;
import tt::util::ArrayList;
import tt::util::HashMap;

let parser = new ArgparseExt();
let cfg = new HashMap<string, Variant>();
cfg.put("type", "bool");
parser.addArgument("verbose", cfg);

let sub = parser.addSubcommand("run", "run a job");
let args = new ArrayList<string>();
args.add("--verbose");
args.add("run");
args.add("--file");
args.add("data.txt");

let result = parser.parse(args);
io::println(result.get("subcommand") as string);   // run
```

## Notes

- `parse` handles `--key value`, boolean `--flag` arguments (when the config
  `type` is `"bool"`), positional arguments (stored as `arg<index>`), and
  subcommands (stored under `"subcommand"`).
- Defaults declared in an argument's config are pre-populated in the result.
- `addMutuallyExclusiveGroup` returns a group but does not register it on the
  parser; mutual exclusivity is recorded per argument and is not enforced by
  `parse`.
- Group arguments are not consulted by `parse`; only top-level `arguments`
  affect flag detection and defaults.
- A `--key` with no following value is stored as boolean `true`.
