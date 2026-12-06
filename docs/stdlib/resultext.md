# resultext

`tt.util.ResultExt` provides composable helpers for `tt::lang::Result`, built on `Variant` so they work with any Ok/Err payload types.

```titrate
import tt.util.ResultExt;
```

## API

| Signature | Description |
|-----------|-------------|
| `mapOk(r: Result, f: fn(Variant): Variant): Result` | Map the Ok value; leave Err unchanged. |
| `mapErrTo(r: Result, f: fn(Variant): Variant): Result` | Map the Err value; leave Ok unchanged. |
| `andThen(r: Result, f: fn(Variant): Result): Result` | Chain a Result-producing function on Ok. |
| `orElse(r: Result, f: fn(Variant): Result): Result` | Provide an alternative when Err. |
| `unwrapOr(r: Result, fallback: Variant): Variant` | Ok value or `fallback`. |
| `unwrapOrElse(r: Result, f: fn(Variant): Variant): Variant` | Ok value or compute from Err. |
| `flatten(r: Result): Result` | Flatten `Result<Result<...>>` one level. |
| `transpose(r: Result): Variant` | `Result<Optional<T>>` to `Optional<Result<T>>`. |

## Example

```titrate
import tt.util.ResultExt;

let r = Result.ok(21);
let doubled = mapOk(r, fn(v: Variant): Variant => (v as int) * 2);
io::println(doubled.isOk() ? "ok" : "err");

let fallback = unwrapOr(Result.err("missing"), 99);  // 99
```

## Notes

- `transpose` uses the `Optional` type and its VM `Variant` cast; the module's own notes flag that the cast is not yet accepted by the strict analyzer, so it is untested by the bundled self-tests.
- `unwrapOrElse` on a present Result calls `unwrapOr(null)` internally, so a stored `null` Ok value returns the fallback path.
- These helpers accept a raw `Result` and return one; they do not add methods to the type.
