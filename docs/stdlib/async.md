# Async

Asynchronous task submission backed by a shared thread pool. `async` returns a
`Future<T>` that resolves when the task completes.

```titrate
import tt::concurrent::Async;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `async` | `async<T>(task: fn(): T): Future<T>` | Submit a task and return its future |

## Example

```titrate
import tt::concurrent::Async;
import tt::concurrent::Future;

let future: Future<int> = Async.async<int>(fn(): int {
    return 21 * 2;
});
io::println(Integer.toString(future.get()));  // 42
```

## Notes

- The pool is created lazily with four workers on first use and shared for the
  life of the process.
- Due to a VM limitation (`Thread_spawn` runs synchronously because `Rc<>` is
  not Send-safe), tasks may execute on the calling thread; the `Future` API is
  preserved so consumer code stays forward-compatible with a truly concurrent
  runtime.
- A task that throws resolves its future exceptionally; callers should check
  `hasError`/`getError` on the returned `Future`.
