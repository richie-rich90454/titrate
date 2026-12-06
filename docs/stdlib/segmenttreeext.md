# segmenttreeext

The `tt.datastruct.SegmentTreeExt` module provides `SegmentTreeExt<E>`, a generic range-aggregate tree parameterized by an associative combine function and an identity element.

```titrate
import tt::datastruct::SegmentTreeExt;
```

## API

| Signature | Description |
|---|---|
| `fn init(combine: fn(E, E): E, identity: E)` | Create an empty tree; `combine` must be associative with `identity` as its neutral element. |
| `build(values: ArrayList<E>): void` | Rebuild the tree from a list. |
| `update(index: int, value: E): void` | Replace one element; out-of-range indices are ignored. |
| `query(lo: int, hi: int): E` | Combine over the inclusive range `[lo, hi]`; returns `identity` when empty or `lo > hi`. |
| `size(): int` | Number of elements. |

## Example

```titrate
let plus: fn(int, int): int = fn(a: int, b: int): int { return a + b; };
let tree: SegmentTreeExt<int> = new SegmentTreeExt<int>(plus, 0);

let values: ArrayList<int> = new ArrayList<int>();
values.add(1); values.add(2); values.add(3); values.add(4); values.add(5);
tree.build(values);

io::println(Integer.toString(tree.query(0, 4)));  // 15
io::println(Integer.toString(tree.query(1, 3)));  // 9

tree.update(2, 10);
io::println(Integer.toString(tree.query(0, 4)));  // 22
io::println(Integer.toString(tree.query(2, 1)));  // 0, empty range
```

## Notes

- `combine` must be associative; min, max, sum, and gcd all work, but non-associative functions may give surprising results.
- `query` is inclusive on both ends and silently returns `identity` for an inverted or empty range.
