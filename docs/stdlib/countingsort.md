# CountingSort

Stable counting sort over `ArrayList<int>` using the value range.

```titrate
import tt::algorithms::CountingSort;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `countingSort` | `countingSort(arr: ArrayList<int>): ArrayList<int>` | Return a new ascending sorted list |

## Example

```titrate
let input: ArrayList<int> = new ArrayList<int>();
input.add(-1); input.add(4); input.add(-1); input.add(2);

let sorted: ArrayList<int> = countingSort(input); // [-1, -1, 2, 4]
```

## Notes

- Handles negatives by offsetting with the minimum value.
- Stable: equal values keep their original order.
- Returns a new list; the input is untouched.
- Time and space O(n + k) where `k = max - min + 1`; a very wide value range allocates a correspondingly large counts array.
