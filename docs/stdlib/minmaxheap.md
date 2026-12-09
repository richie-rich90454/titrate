# minmaxheap

The `tt.datastruct.MinMaxHeap` module provides `MinMaxHeap<E>`, a sorted integer buffer that exposes both the minimum and maximum in O(1).

```titrate
import tt::datastruct::MinMaxHeap;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty heap. |
| `push(value: int): void` | Insert an integer, keeping the buffer sorted. |
| `peekMin(): int` | Smallest value, or `0` if empty. |
| `peekMax(): int` | Largest value, or `0` if empty. |
| `popMin(): int` | Remove and return the smallest value, or `0` if empty. |
| `size(): int` | Number of elements. |

## Example

```titrate
let h: MinMaxHeap<int> = new MinMaxHeap<int>();
h.push(3); h.push(1); h.push(7); h.push(1); h.push(9);

io::println(Integer.toString(h.peekMin()));  // 1
io::println(Integer.toString(h.peekMax()));  // 9
io::println(Integer.toString(h.popMin()));   // 1
io::println(Integer.toString(h.size()));     // 4
```

## Notes

- Despite the type parameter, storage is `ArrayList<int>`: this heap works with integers only.
- Empty reads and pops return `0`, which is indistinguishable from a real zero element.
- Insert is a binary search plus O(n) shifting; there is no `popMax`.
