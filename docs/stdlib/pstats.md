# pstats

The `tt.profile.PStats` module aggregates profiler statistics per function and offers sorting, printing, directory stripping and JSON persistence, mirroring Python's `pstats`.

```titrate
import tt.profile.PStats;
```

## API

`FunctionStat` holds one function's data:

| Field | Type |
|-------|------|
| `name` | `string` |
| `callCount` | `int` |
| `totalTime` | `long` |
| `cumulativeTime` | `long` |
| `callers` | `ArrayList<string>` |
| `callees` | `ArrayList<string>` |

`PStats` methods:

| Signature | Description |
|-----------|-------------|
| `add(name: string, callCount: int, totalTime: long, cumulativeTime: long): void` | Add or accumulate a function entry. |
| `recordCall(caller: string, callee: string): void` | Record that `caller` invoked `callee`. |
| `strip_dirs(): PStats` | Reduce names to base file names; returns `this`. |
| `sort_stats(key: string): PStats` | Set sort key: `"calls"`, `"total"`, `"cumulative"`, `"name"`. |
| `print_stats(restriction: int): void` | Print sorted rows (`0` = all). |
| `print_callers(restriction: int): void` | Print who called each function. |
| `print_callees(restriction: int): void` | Print whom each function called. |
| `add_stats(other: PStats): PStats` | Merge another stats object; returns `this`. |
| `dump(filename: string): void` | Write statistics as JSON. |
| `load_stats(filename: string): PStats` | Load JSON stats; returns `this`. |

Module-level:

| Signature | Description |
|-----------|-------------|
| `load_stats(filename: string): PStats` | Create a `PStats` from a file. |

## Example

```titrate
import tt.profile.PStats;

let stats = new PStats();
stats.add("main", 1, 120L, 500L);
stats.add("parse", 3, 90L, 90L);
stats.recordCall("main", "parse");
stats.sort_stats("cumulative").print_stats(0);
stats.dump("profile.json");

let loaded = load_stats("profile.json");
```

## Notes

- `sort_stats` returns `this`, so calls chain.
- `strip_dirs` is idempotent; calling it twice returns the same object unchanged.
- Times are stored as `long`; JSON round-trips them through `double`, so very large values lose precision.
- `print_stats` writes to stdout via `io::println`.
