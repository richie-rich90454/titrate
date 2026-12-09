# callcounter

The `tt.profile.CallCounter` class tracks per-name call counts and produces a deterministic sorted report. Names are kept in insertion order; the report sorts by descending count with name as the tie-breaker.

```titrate
import tt.profile.CallCounter;
```

## API

| Signature | Description |
|-----------|-------------|
| `new CallCounter()` | Create an empty counter. |
| `increment(name: string): void` | Record one call to `name`. |
| `add(name: string, n: int): void` | Record `n` calls; `n <= 0` is ignored. |
| `count(name: string): int` | Count for `name` (0 when unseen). |
| `nameCount(): int` | Number of distinct names. |
| `totalCalls(): int` | Total calls across all names. |
| `sortedNames(): ArrayList<string>` | Names by descending count, ties by name. |
| `report(): string` | One `"<name>: <count>"` line per name, most-called first. |

## Example

```titrate
import tt.profile.CallCounter;

let c = new CallCounter();
c.increment("parse");
c.add("run", 3);
c.add("run", 2);
c.increment("main");

io::println(Integer.toString(c.count("run")));  // 5
io::println(c.report());
// run: 5
// main: 1
// parse: 1
```

## Notes

- `add` with `n <= 0` does nothing and does not create an entry.
- `sortedNames` uses insertion sort, so it is O(n^2) in the number of distinct names.
- `counts` and `order` are public fields; mutating them directly bypasses the bookkeeping.
