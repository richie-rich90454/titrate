# functionext

`tt.util.FunctionExt` provides higher-order helpers: composition, piping, currying and argument manipulation. Names carry an `Fn` suffix to stay distinct from `tt.functools`.

```titrate
import tt.util.FunctionExt;
```

## API

| Signature | Description |
|-----------|-------------|
| `composeFn<A, B, C>(f: fn(B): C, g: fn(A): B): fn(A): C` | `x -> f(g(x))`. |
| `pipeFn<A, B, C>(f: fn(A): B, g: fn(B): C): fn(A): C` | `x -> g(f(x))`. |
| `curryFn<A, B, C>(f: fn(A, B): C): fn(A): fn(B): C` | Binary to chain of unary. |
| `uncurryFn<A, B, C>(f: fn(A): fn(B): C): fn(A, B): C` | Inverse of `curryFn`. |
| `flipFn<A, B, C>(f: fn(A, B): C): fn(B, A): C` | Swap the two arguments. |
| `applyFn<A, B>(f: fn(A): B, value: A): B` | Invoke `f` with one value. |
| `identityFn<T>(value: T): T` | Return the argument unchanged. |

## Example

```titrate
import tt.util.FunctionExt;

let inc = fn(x: int): int => x + 1;
let dbl = fn(x: int): int => x * 2;

let composed = composeFn<int, int, int>(inc, dbl); // inc(dbl(x))
let piped = pipeFn<int, int, int>(inc, dbl);       // dbl(inc(x))
io::println(Integer.toString(composed(3))); // 7
io::println(Integer.toString(piped(3)));    // 8
```

## Notes

- `composeFn` applies `g` first then `f`; `pipeFn` applies `f` first then `g`.
- All helpers are generic over type parameters supplied explicitly at the call site.
