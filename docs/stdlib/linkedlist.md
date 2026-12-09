# linkedlist

`tt.util.LinkedList<E>` is a doubly-linked list with O(1) insertion and removal at both ends and O(n) indexed access.

```titrate
import tt.util.LinkedList;
```

## API

| Signature | Description |
|-----------|-------------|
| `new LinkedList<E>()` | Create an empty list. |
| `addFirst(element: E): void` | Insert at the front. |
| `addLast(element: E): void` | Append at the back. |
| `add(index: int, value: E): void` | Insert at an index (clamped to the ends). |
| `removeFirst(): E` | Remove and return the front, or `null`. |
| `removeLast(): E` | Remove and return the back, or `null`. |
| `remove(index: int): E` | Remove at an index, or `null` if out of range. |
| `getFirst(): E` / `getLast(): E` | Peek the ends, or `null`. |
| `get(index: int): E` | Item at an index, or `null`. |
| `indexOf(value: E): int` | First index of `value`, or `-1`. |
| `contains(element: E): bool` | Whether the element exists. |
| `size(): int` / `isEmpty(): bool` | Size and emptiness. |
| `toArray(): ArrayList<E>` | Copy to an `ArrayList`. |
| `clear(): void` | Remove everything. |
| `toString(): string` | `[a, b, ...]`. |
| `reverse(): void` | Reverse in place. |
| `removeIf(predicate: fn(E): bool): void` | Remove matching elements. |
| `unique(): void` | Remove duplicates, keeping the first occurrence. |
| `splice(index: int, other: LinkedList<E>): void` | Move all elements of `other` in at `index`; `other` becomes empty. |
| `sort(comparator: fn(E, E): int): LinkedList<E>` | New sorted list (does not modify this one). |
| `merge(other: LinkedList<E>, comparator: fn(E, E): int): LinkedList<E>` | Merge two sorted lists into a new one. |

## Example

```titrate
import tt.util.LinkedList;

let list = new LinkedList<int>();
list.addLast(3);
list.addLast(1);
list.addLast(2);

let sorted = list.sort(fn(a: int, b: int): int => a - b);
io::println(sorted.toString()); // [1, 2, 3]
io::println(list.toString());   // [3, 1, 2] (unchanged)
```

## Notes

- `sort` is documented as merge sort but is implemented as insertion sort, O(n^2).
- Empty removals and out-of-range access return `null` rather than throwing.
- `splice` transfers the other list's nodes and empties the other list.
