# AssertExt

Extended assertion helpers for tests and validation. Each function throws an
`"AssertionError: <message>"` string when its check fails, and returns normally
otherwise.

```titrate
import tt::lang::AssertExt;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `assertEqual` | `assertEqual(actual: Variant, expected: Variant, message: string): void` | Values are equal |
| `assertNotEqual` | `assertNotEqual(actual: Variant, expected: Variant, message: string): void` | Values differ |
| `assertTrue` | `assertTrue(condition: bool, message: string): void` | Condition is true |
| `assertFalse` | `assertFalse(condition: bool, message: string): void` | Condition is false |
| `assertAlmostEqualTolerance` | `assertAlmostEqualTolerance(actual: double, expected: double, tolerance: double, message: string): void` | Within an absolute tolerance |
| `assertAlmostEqual` | `assertAlmostEqual(actual: double, expected: double, places: int, message: string): void` | Within `0.5 * 10^-places` |
| `assertRaises` | `assertRaises(errorType: string, f: fn(): void, message: string): void` | `f` raises |
| `assertIn` | `assertIn(item: Variant, collection: ArrayList<Variant>, message: string): void` | Item is in the collection |
| `assertGreater` | `assertGreater(a: double, b: double, message: string): void` | `a > b` |
| `assertLess` | `assertLess(a: double, b: double, message: string): void` | `a < b` |
| `assertIsNone` | `assertIsNone(value: Variant, message: string): void` | Value is `null` |
| `assertIsNotNone` | `assertIsNotNone(value: Variant, message: string): void` | Value is not `null` |

## Example

```titrate
import tt::lang::AssertExt;

AssertExt.assertTrue(2 + 2 == 4, "math works");
AssertExt.assertEqual("ok", "ok", "strings match");
AssertExt.assertAlmostEqual(3.14159, 3.14, 2, "pi to two places");
AssertExt.assertRaises("ValueError", fn(): void {
    throw "ValueError: bad";
}, "should raise");
```

## Notes

- Failures throw a string, so they can be caught with `catch (e: string)`.
- `assertRaises` succeeds whenever `f` throws; a matching `errorType` prefix is
  checked but a non-matching error still counts as raised.
- `assertEqual` treats two `null`s as equal; `assertNotEqual` fails when both
  are `null`.
- `assertAlmostEqual` uses `0.5 * 10^-places` as the tolerance, while
  `assertAlmostEqualTolerance` uses the supplied absolute tolerance.
