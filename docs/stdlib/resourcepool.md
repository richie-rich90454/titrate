# ResourcePool

`ResourcePool<T>` is a bounded pool of reusable handles. `acquire` takes the oldest available resource; `release` returns it to the tail of the queue.

```titrate
import tt::platform::ResourcePool;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `ResourcePool.init` | `init(capacity: int)` | Create a pool; negative capacity becomes 0 |
| `ResourcePool.add` | `add(resource: T): bool` | Add a resource; `false` once at capacity |
| `ResourcePool.acquire` | `acquire(): T` | Take the oldest available resource, or `null` |
| `ResourcePool.release` | `release(resource: T): bool` | Return a resource that is in use |
| `ResourcePool.availableCount` | `availableCount(): int` | Free resources |
| `ResourcePool.inUseCount` | `inUseCount(): int` | Checked-out resources |
| `ResourcePool.capacity` | `capacity(): int` | Configured capacity |

## Example

```titrate
let pool: ResourcePool<int> = new ResourcePool<int>(2);
pool.add(1);
pool.add(2);

let a: int = pool.acquire(); // 1
let b: int = pool.acquire(); // 2
let none: int = pool.acquire(); // null
pool.release(a);            // true
let again: int = pool.acquire(); // 1
```

## Notes

- Capacity is the maximum of available plus in-use resources.
- `acquire` returns `null` when the pool is empty, so the element type must be nullable at that call site.
- `release` returns `false` if the resource is not currently checked out.
