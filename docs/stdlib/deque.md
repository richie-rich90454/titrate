# deque

`tt.util.Deque` is a double-ended queue with an optional maximum length. It is backed by `RingDeque` for O(1) push/pop at both ends.

```titrate
import tt.util.Deque;
```

## API

| Signature | Description |
|-----------|-------------|
| `new Deque()` | Create an unbounded deque. |
| `initWithMaxLen(maxLen: int)` | Reset with a maximum length. |
| `pushLeft(item: Variant): void` / `pushRight(item: Variant): void` | Add at either end. |
| `popLeft(): Variant` / `popRight(): Variant` | Remove and return an end item; throws when empty. |
| `peekLeft(): Variant` / `peekRight(): Variant` | View an end item. |
| `size(): int` / `isEmpty(): bool` | Size and emptiness. |
| `rotate(n: int): void` | Rotate right `n` steps (negative rotates left). |
| `rotate(d: ArrayList, n: int): void` | Static: rotate an `ArrayList` in place. |
| `indexOf(item: Variant): int` | Index of `item`, or `-1`. |
| `contains(item: Variant): bool` | Whether `item` is present. |
| `clear(): void` | Remove everything. |
| `iterator(): ArrayListIterator<Variant>` | Iterator over a snapshot. |
| `insert(index: int, element: Variant): void` | Insert at an index. |
| `copy(): Deque` | Shallow copy. |
| `extendLeft(other: Deque): void` | Prepend elements from another deque. |
| `count(item: Variant): int` | Number of occurrences. |
| `remove(item: Variant): void` | Remove the first occurrence; throws if missing. |
| `reversed(): Deque` | New deque in reverse order. |

## Example

```titrate
import tt.util.Deque;

let d = new Deque();
d.pushRight("a");
d.pushRight("b");
d.pushLeft("z");

io::println(d.popLeft() as string); // z
d.rotate(1);
io::println(Integer.toString(d.size())); // 2
```

## Notes

- When a maximum length is set, pushes trim from the opposite end.
- `popLeft`/`popRight` throw `"DequeError: pop from empty deque"`; `remove` throws when the item is absent.
- Items are `Variant`.
