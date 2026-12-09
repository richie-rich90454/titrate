# RadixSort

LSD radix sort (base 10) over `ArrayList<int>`.

```titrate
import tt::algorithms::RadixSort;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `radixSort` | `radixSort(arr: ArrayList<int>): ArrayList<int>` | Return a new ascending sorted list |

## Example

```titrate
let input: ArrayList<int> = new ArrayList<int>();
input.add(121); input.add(4); input.add(20); input.add(4);

let sorted: ArrayList<int> = radixSort(input); // [4, 4, 20, 121]
io::println(Integer.toString(input.get(0)));   // 121 (input untouched)
```

## Notes

- Precondition: all values are non-negative. Digit extraction uses `/` and `%`, so negative values are not sorted correctly.
- Returns a new list; the input is not modified.
- Time: O(d * (n + 10)) with `d` digits; space: O(n).
