# AvlTree

A height-balanced binary search tree keyed by `K` with values `V`. It performs
single and double rotations to keep `height()` logarithmic after inserts and
deletes.

```titrate
import tt::datastruct::AvlTree;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init()` | Create an empty tree with the default comparator |
| `put` | `put(key: K, value: V): void` | Insert or update a key |
| `get` | `get(key: K): V` | Value for a key, or `null` |
| `contains` | `contains(key: K): bool` | Whether a key exists |
| `remove` | `remove(key: K): bool` | Delete a key; true if it existed |
| `size` | `size(): int` | Number of entries |
| `isEmpty` | `isEmpty(): bool` | Whether the tree is empty |
| `height` | `height(): int` | Tree height (-1 empty, 0 single node) |

## Example

```titrate
import tt::datastruct::AvlTree;

let tree = new AvlTree<int, string>();
tree.put(1, "one");
tree.put(2, "two");
tree.put(3, "three");

io::println(tree.get(2));                       // two
io::println(Boolean.toString(tree.contains(3))); // true
io::println(Integer.toString(tree.height()));    // 2
tree.remove(2);
io::println(Integer.toString(tree.size()));      // 2
```

## Notes

- The comparator is fixed at construction to the default `<`/`>` ordering, so
  keys must support those operators; there is no constructor overload for a
  custom comparator.
- `height()` returns -1 for an empty tree and 0 for a single node.
- `put` on an existing key overwrites the value; `remove` returns false for a
  missing key.
- `get` returns `null` for a missing key, so `V` must tolerate null or callers
  should check `contains` first.
