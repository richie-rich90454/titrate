# BTree

A B-tree of order `m` holding `int` keys: at most `m` children and `m - 1` keys per node. Orders are normalised to an even value of at least 4 so splits stay balanced. Supports ordered insert, search, removal, and in-order key enumeration.

```titrate
import tt::datastruct::BTree;
import tt::util::ArrayList;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(order: int)` | Create a tree; order clamps to >= 4 and is rounded up to even. |
| `insert` | `insert(key: int): void` | Insert a key; duplicates are ignored. |
| `search` | `search(key: int): bool` | Membership test. |
| `remove` | `remove(key: int): bool` | Remove a key; false if absent. |
| `firstKey` | `firstKey(): int` | Smallest key. |
| `lastKey` | `lastKey(): int` | Largest key. |
| `keys` | `keys(): ArrayList<int>` | All keys in ascending order. |
| `height` | `height(): int` | Tree height in levels. |
| `size` | `size(): int` | Number of keys. |
| `isEmpty` | `isEmpty(): bool` | True when no keys. |

## Example

```titrate
let tree: BTree = new BTree(4);
tree.insert(5);
tree.insert(3);
tree.insert(7);

io::println(Boolean.toString(tree.search(3))); // true
io::println(Integer.toString(tree.firstKey())); // 3
io::println(Integer.toString(tree.lastKey()));  // 7

tree.remove(5);
io::println(Integer.toString(tree.size())); // 2
```

## Notes

- Keys are `int` only; there is no generic value parameter (see `BTreeMap`).
- `insert` of an existing key is a no-op.
- `firstKey`/`lastKey` on an empty tree read from an empty node and are not guarded.
