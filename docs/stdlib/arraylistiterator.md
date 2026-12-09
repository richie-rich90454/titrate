# ArrayListIterator

An `Iterator<T>` over an `ArrayList<T>` that tracks a position and can be
rewound or drained. It is the iterator type returned by `ArrayList.iterator()`.

```titrate
import tt::util::ArrayListIterator;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `ArrayListIterator(list: ArrayList<T>)` | Wrap a list, starting at index 0 |
| `hasNext` | `hasNext(): bool` | Whether more elements remain |
| `next` | `next(): T` | Return the current element and advance |
| `reset` | `reset(): void` | Rewind to the start |
| `forEachRemaining` | `forEachRemaining(action: fn(T): void): void` | Apply an action to the rest |

## Example

```titrate
import tt::util::ArrayList;
import tt::util::ArrayListIterator;

let list = new ArrayList<int>();
list.add(10);
list.add(20);
list.add(30);

let it = new ArrayListIterator<int>(list);
while (it.hasNext()) {
    io::println(Integer.toString(it.next()));
}

it.reset();
it.forEachRemaining(fn(x: int): void {
    io::println(Integer.toString(x));
});
```

## Notes

- `next` does not check bounds; call `hasNext` first or it will index past the
  end.
- The iterator holds a reference to the underlying list, so external changes
  to the list are visible while iterating.
- `reset` is not part of the base `Iterator` interface; it is specific to this
  class.
