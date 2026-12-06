# sorteddict

The `tt.datastruct.SortedDict` module provides `SortedDict<K, V>`, a map whose keys stay sorted by a caller-supplied comparator while values live in a hash map.

```titrate
import tt::datastruct::SortedDict;
```

## API

| Signature | Description |
|---|---|
| `fn init(compare: fn(K, K): int)` | Create an empty sorted dictionary. |
| `put(key: K, value: V): bool` | Insert or replace; returns true when the key is new. |
| `get(key: K): V` | Value for `key`, or `null`. |
| `remove(key: K): V` | Remove and return the value, or `null` if absent. |
| `containsKey(key: K): bool` | Check for a key. |
| `size(): int` | Number of entries. |
| `isEmpty(): bool` | True when empty. |
| `keys(): ArrayList<K>` | Sorted keys as a copy. |
| `values(): ArrayList<V>` | Values in key order. |
| `firstKey(): K` | Smallest key, or `null`. |
| `lastKey(): K` | Largest key, or `null`. |
| `keyAt(index: int): K` | Key at sorted position, or `null` if out of range. |

## Example

```titrate
let cmp: fn(int, int): int = fn(a: int, b: int): int { return a - b; };
let d: SortedDict<int, string> = new SortedDict<int, string>(cmp);
d.put(2, "b");
d.put(1, "a");
d.put(3, "c");

io::println(d.firstKey() == 1 ? "one" : "other");  // one
let keys: ArrayList<int> = d.keys();               // [1, 2, 3]
let old: string = d.remove(2);                     // b
io::println(Boolean.toString(d.containsKey(2)));   // false
```

## Notes

- The comparator defines key order and must agree with equality for correct lookups.
- Keys are stored in a sorted list, so insertion and removal shift elements: O(n) after the binary search.
