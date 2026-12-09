# FutureExt

Combinators over an already-computed `Future<T>`.

```titrate
import tt::async::FutureExt;
import tt::concurrent::Future;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `FutureExt.init` | `init(future: Future<T>)` | Wrap a future |
| `FutureExt.future` | `future(): Future<T>` | Underlying future |
| `FutureExt.isDone` | `isDone(): bool` | Whether it completed |
| `FutureExt.isSuccess` | `isSuccess(): bool` | Done and not failed |
| `FutureExt.map` | `map<R>(mapper: fn(T): R): Future<R>` | Transform the value |
| `FutureExt.flatMap` | `flatMap<R>(mapper: fn(T): Future<R>): Future<R>` | Chain into another future |
| `FutureExt.filter` | `filter(predicate: fn(T): bool): Future<T>` | Keep the value only if it passes |
| `FutureExt.recover` | `recover(handler: fn(string): T): Future<T>` | Map an error to a value |
| `FutureExt.getOrElse` | `getOrElse(defaultValue: T): T` | Value, or the default on failure/pending |

## Example

```titrate
let f: Future<int> = new Future<int>();
f.complete(10);

let ext: FutureExt<int> = new FutureExt<int>(f);
let doubled: Future<int> = ext.map(fn(x: int): int => x * 2); // 20
let kept: Future<int> = ext.filter(fn(x: int): bool => x > 5); // 10
let fallback: int = ext.getOrElse(0);                          // 10
```

## Notes

- Combinators only act when the underlying future is already done. On a pending future they return a pending future instead of registering callbacks.
- `filter` completes exceptionally with `"predicate failed"` when the predicate rejects.
- `recover` handles a failed future; a successful one passes its value through.
