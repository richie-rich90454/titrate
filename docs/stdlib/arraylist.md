# ArrayList

Growable, indexable array with in-place and functional helpers.

```titrate
import tt::util::ArrayList;
```

## API

| Signature | Description |
|---|---|
| `ArrayList.init()` | Create an empty list. |
| `add(element: T): void` | Append. |
| `add(index: int, value: T): void` | Insert at an index. |
| `set(index: int, value: T): void` | Replace at an index. |
| `get(index: int): T` | Read at an index. |
| `size(): int` | Element count. |
| `sort(): void` | Sort in place (natural order). |
| `lastIndexOf(element: T): int` | Last matching index, or -1. |
| `subList(fromIndex: int, toIndex: int): ArrayList<T>` | New list for the half-open range. |
| `ensureCapacity(minCapacity: int): void` | Grow storage if needed. |
| `reserve(capacity: int): void` | Reserve storage. |
| `trimToSize(): void` | Shrink storage to the current size. |
| `containsAll(other: ArrayList<T>): bool` | True if every element of `other` is present. |
| `addAll(other: ArrayList<T>): void` | Append every element. |
| `removeAll(other: ArrayList<T>): void` | Remove every element found in `other`. |
| `retainAll(other: ArrayList<T>): void` | Keep only elements found in `other`. |
| `iterator(): ArrayListIterator<T>` | Iterator over the list. |
| `remove(index: int): T` | Remove and return the element at an index. |
| `pop(): T` | Remove and return the last element. |
| `contains(value: T): bool` | Membership test. |
| `indexOf(value: T): int` | First matching index, or -1. |
| `clear(): void` | Remove everything. |
| `isEmpty(): bool` | True when empty. |
| `clone(): ArrayList<T>` | Shallow copy. |
| `toString(): string` | Display form. |
| `forEach(fn: fn(T): void): void` | Run a callback per element. |
| `map(fn: fn(T): T): ArrayList<T>` | Transform into a new list. |
| `mapTo<R>(mapper: fn(T): R): ArrayList<R>` | Transform into a new list of another type. |
| `filter(fn: fn(T): bool): ArrayList<T>` | Keep matching elements in a new list. |
| `slice(start: Variant, stop: Variant, step: Variant): ArrayList<T>` | Python-style slice. |
| `sortWithComparator(list: ArrayList<string>, comp: fn(string, string): int): void` | Top-level string sort with a comparator. |
| `reverseList(list: ArrayList<string>): void` | Top-level in-place reverse. |
| `copyList(list: ArrayList<string>): ArrayList<string>` | Top-level copy. |
| `extendList(target: ArrayList<string>, source: ArrayList<string>): void` | Top-level append-all. |
| `indexOf(list: ArrayList<string>, item: string, start: int): int` | Top-level search from an offset. |
| `countItem(list: ArrayList<string>, item: string): int` | Top-level occurrence count. |
| `removeItem(list: ArrayList<string>, item: string): bool` | Top-level remove-first. |

## Example

```titrate
import tt::util::ArrayList;

let xs: ArrayList<int> = new ArrayList<int>();
xs.add(3); xs.add(1); xs.add(2);
xs.sort();
io::println(Integer.toString(xs.get(0)));        // 1
io::println(Integer.toString(xs.pop()));         // 3
io::println(Boolean.toString(xs.contains(2)));   // true

let evens: ArrayList<int> = xs.filter(fn(n: int): bool { return n % 2 == 0; });
io::println(Integer.toString(evens.size()));     // 1
```

## Notes

- `sort()` sorts in place; there is no comparator overload on the class (use `sortWithComparator` for strings).
- `slice(start, stop, step)` takes `Variant` arguments; pass `null` to omit a bound. Negative indices count from the end and a step of 0 is treated as 1.
- `pop()` removes the last element; `remove(index)` returns the removed element.
- `map`, `mapTo`, `filter`, `clone`, `subList` and `slice` return new lists; `addAll`, `removeAll` and `retainAll` mutate the receiver.
