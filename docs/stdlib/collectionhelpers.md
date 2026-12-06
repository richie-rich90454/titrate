# collectionhelpers

The `tt.datastruct.CollectionHelpers` module provides one-expression collection tasks built only on `HashMap`, `ArrayList`, and `HashSet`. There are no closures or custom comparators, so callers precompute anything a lambda would normally derive.

```titrate
import tt::datastruct::CollectionHelpers;
```

## API

| Signature | Description |
|---|---|
| `countFrequencies(items: ArrayList<string>): HashMap<string, int>` | Count occurrences of each string. O(n) expected. |
| `groupByKeys(items: ArrayList<string>, keys: ArrayList<string>): HashMap<string, ArrayList<string>>` | Group items by a parallel precomputed key list. O(n) expected. |
| `topK(values: ArrayList<int>, k: int): ArrayList<int>` | Return the k largest values, descending. |
| `dedupe(items: ArrayList<string>): ArrayList<string>` | Keep the first occurrence of each string, in input order. O(n) expected. |
| `mergeMaps<K, V>(left: HashMap<K, V>, right: HashMap<K, V>): HashMap<K, V>` | New map with left entries, then right entries overriding. |
| `window<T>(items: ArrayList<T>, width: int): ArrayList<ArrayList<T>>` | Sliding windows of the given width. |

## Example

```titrate
let words: ArrayList<string> = new ArrayList<string>();
words.add("apple");
words.add("pear");
words.add("apple");

let counts: HashMap<string, int> = CollectionHelpers.countFrequencies(words);
io::println(Integer.toString(counts.get("apple")));  // 2

let values: ArrayList<int> = new ArrayList<int>();
values.add(4); values.add(9); values.add(1); values.add(7);
let top: ArrayList<int> = CollectionHelpers.topK(values, 3);  // [9, 7, 4]
let unique: ArrayList<string> = CollectionHelpers.dedupe(words);  // [apple, pear]

let windows: ArrayList<ArrayList<int>> = CollectionHelpers.window(values, 3);
io::println(Integer.toString(windows.size()));  // 2
```

## Notes

- `groupByKeys` walks `items` by index and reads `keys` at the same index; pass at least as many keys as items.
- `window` returns an empty list when `width <= 0` or the list is shorter than `width`.
- `topK` returns fewer than `k` values when the input is smaller, and an empty list when `k <= 0`.
