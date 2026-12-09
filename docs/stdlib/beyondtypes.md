# beyondtypes

The `tt.datastruct.BeyondTypes` module describes the collections in this library that fall outside the Java/C++/Python union, giving each type name and a one-line justification.

```titrate
import tt::datastruct::BeyondTypes;
```

## API

| Signature | Description |
|---|---|
| `summary(): string` | All entries as newline-separated `Name \| justification` lines, with no trailing newline. |

## Example

```titrate
let text: string = BeyondTypes.summary();
let lines: ArrayList<string> = String.split(text, "\n");
io::println(Integer.toString(lines.size()));

let first: string = lines.get(0);
io::println(first);  // PersistentMap | Java/C++/Python unmodifiable maps freeze one instance; ...
```

## Notes

- The list covers types such as `PersistentMap`, `ArenaMap`, `CapabilityCollection`, `OrderedMultiDict`, `SparseArray`, and `IntervalMap`.
- The text mirrors `docs/collections-beyond.md`; the module itself is the canonical machine-readable summary.
