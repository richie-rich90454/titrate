# MergeSortExt

Stable top-down merge sort that returns a new list.

```titrate
import tt::algorithms::MergeSortExt;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `mergeSortInts` | `mergeSortInts(arr: ArrayList<int>): ArrayList<int>` | New ascending sorted list of integers |
| `mergeSortStrings` | `mergeSortStrings(arr: ArrayList<string>): ArrayList<string>` | New lexicographically sorted list of strings |

## Example

```titrate
let input: ArrayList<int> = new ArrayList<int>();
input.add(3); input.add(1); input.add(3); input.add(2);

let sorted: ArrayList<int> = mergeSortInts(input); // [1, 2, 3, 3]
io::println(Integer.toString(input.get(0)));       // 3 (input untouched)
```

## Notes

- Stable: equal elements keep their original relative order.
- Returns a new list; the input is untouched.
- Time O(n log n), space O(n).
