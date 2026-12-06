# unionfindext

The `tt.datastruct.UnionFindExt` module provides `UnionFindExt<E>`, a disjoint-set over arbitrary elements with hash lookup to dense ids, path compression, and union by rank.

```titrate
import tt::datastruct::UnionFindExt;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty disjoint-set. |
| `add(value: E): bool` | Register an element; returns true if it was new. |
| `find(value: E): E` | Representative element of the group, or `null` if absent. |
| `union(a: E, b: E): bool` | Merge the groups of `a` and `b`; true only when two groups merged. |
| `connected(a: E, b: E): bool` | True when both are present and in the same group. |
| `componentSize(value: E): int` | Size of the group containing `value`; `0` if absent. |
| `count(): int` | Number of registered elements. |
| `groups(): int` | Number of disjoint groups. |

## Example

```titrate
let uf: UnionFindExt<string> = new UnionFindExt<string>();
uf.add("a");
uf.add("b");
uf.add("c");

io::println(Boolean.toString(uf.union("a", "b")));  // true
io::println(Boolean.toString(uf.union("a", "b")));  // false, already merged
io::println(Boolean.toString(uf.connected("a", "b"))); // true
io::println(Integer.toString(uf.componentSize("a")));  // 2
io::println(Integer.toString(uf.groups()));            // 2
io::println(uf.find("zzz"));                           // null
```

## Notes

- Operations on unregistered elements are safe: `find` returns `null`, `connected` and `union` return false, and `componentSize` returns `0`.
- `find` returns an element, not an index, so it can be used directly as a group key.
