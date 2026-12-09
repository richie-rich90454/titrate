# priorityqueueext

`tt.util.PriorityQueueExt` is a binary min-heap of `(priority, item)` pairs that supports updating and removing entries by string ID. Lower priority values come out first.

```titrate
import tt.util.PriorityQueueExt;
```

## API

| Signature | Description |
|-----------|-------------|
| `new PriorityQueueExt()` | Create an empty queue. |
| `push(priority: double, item: Variant, id: string): void` | Insert with an ID for later updates. |
| `pop(): Pair<double, Variant>` | Remove and return the lowest-priority entry; throws when empty. |
| `peek(): Pair<double, Variant>` | View the top entry, or `null`. |
| `peek(pq: PriorityQueueExt): Variant` | Static: top item of `pq`, or `null`. |
| `updatePriority(id: string, newPriority: double): bool` | Re-prioritise by ID; returns whether found. |
| `remove(id: string): bool` | Remove by ID; returns whether found. |
| `size(): int` | Number of entries. |
| `isEmpty(): bool` | Whether empty. |
| `drainTo(n: int): ArrayList<Pair<double, Variant>>` | Pop up to `n` entries. |
| `contains(id: string): bool` | Whether an ID exists. |
| `tryPut(priority: double, item: Variant, id: string): bool` | Non-blocking push; always succeeds. |
| `tryGet(): Pair<double, Variant>` | Non-blocking pop; `null` when empty. |

## Example

```titrate
import tt.util.PriorityQueueExt;

let pq = new PriorityQueueExt();
pq.push(5.0, "low", "a");
pq.push(1.0, "high", "b");
pq.updatePriority("a", 0.0);

let top = pq.pop();       // (0.0, "low")
io::println(top.second as string);
```

## Notes

- `pop` throws `"PriorityQueueExtError: pop from empty queue"` when empty; use `tryGet`/`peek` to avoid it.
- IDs should be unique; pushing a duplicate ID overwrites its index mapping.
- `tryPut` always returns `true` because the queue is not capacity-limited.
- `peek` is overloaded: an instance form returning a `Pair` and a static form returning just the item.
