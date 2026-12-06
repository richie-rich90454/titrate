# lazy

`tt.util.Lazy<T>` is a deferred value computed on first access and memoized thereafter.

```titrate
import tt.util.Lazy;
```

## API

| Signature | Description |
|-----------|-------------|
| `new Lazy<T>(supplier: fn(): T)` | Wrap a nullary supplier. |
| `get(): T` | Return the value, invoking the supplier only on first access. |
| `isEvaluated(): bool` | Whether the value has been computed. |
| `reset(): void` | Clear the memo so the next `get` re-runs the supplier. |

Module-level:

| Signature | Description |
|-----------|-------------|
| `lazyOf<T>(supplier: fn(): T): Lazy<T>` | Create a `Lazy` value. |

## Example

```titrate
import tt.util.Lazy;

var calls = 0;
let value = lazyOf<int>(fn(): int {
    calls = calls + 1;
    return 42;
});

io::println(value.isEvaluated() ? "yes" : "no"); // no
io::println(Integer.toString(value.get()));      // 42
value.get();
io::println(Integer.toString(calls));            // 1 (supplier ran once)
```

## Notes

- The supplier runs at most once per evaluation; `reset` is the only way to force re-evaluation.
- Not thread-safe: concurrent `get` calls are not synchronized.
