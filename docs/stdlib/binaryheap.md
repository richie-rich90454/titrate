# binaryheap

The `tt.datastruct.BinaryHeap` module provides `BinaryHeap<E>`, a comparator-driven binary heap with a deterministic array layout.

```titrate
import tt::datastruct::BinaryHeap;
```

## API

| Signature | Description |
|---|---|
| `fn init(cmp: fn(E, E): int)` | Create an empty heap using `cmp` (negative means "first is smaller"). |
| `push(value: E): void` | Insert a value. |
| `peek(): E` | Smallest value by the comparator, or `null` if empty. |
| `pop(): E` | Remove and return the smallest value, or `null` if empty. |
| `size(): int` | Number of elements. |

## Example

```titrate
let cmp: fn(int, int): int = fn(a: int, b: int): int {
    if (a < b) { return -1; }
    if (a > b) { return 1; }
    return 0;
};

let h: BinaryHeap<int> = new BinaryHeap<int>(cmp);
h.push(5); h.push(3); h.push(8); h.push(1);

io::println(Integer.toString(h.peek()));  // 1
io::println(Integer.toString(h.pop()));   // 1
io::println(Integer.toString(h.pop()));   // 3
```

## Notes

- The comparator defines the order; `pop` always yields the minimum under it.
- `peek` and `pop` return `null` on an empty heap.
- Duplicate values are allowed.
