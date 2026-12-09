# SetAlgo

Sorted-set operations over `ArrayList<double>`.

```titrate
import tt::algo::SetAlgo;
import tt::util::ArrayList;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `setUnion` | `setUnion(a: ArrayList<double>, b: ArrayList<double>): ArrayList<double>` | Union, deduplicated |
| `setIntersection` | `setIntersection(a: ArrayList<double>, b: ArrayList<double>): ArrayList<double>` | Elements in both |
| `setDifference` | `setDifference(a: ArrayList<double>, b: ArrayList<double>): ArrayList<double>` | Elements in `a` not in `b` |
| `setSymmetricDifference` | `setSymmetricDifference(a: ArrayList<double>, b: ArrayList<double>): ArrayList<double>` | Elements in exactly one |
| `includes` | `includes(a: ArrayList<double>, b: ArrayList<double>): bool` | Whether `b` is a subset of `a` |
| `nthElement` | `nthElement(data: ArrayList<double>, n: int): double` | nth smallest (0-indexed) via quickselect |

## Example

```titrate
let a: ArrayList<double> = new ArrayList<double>();
a.add(1.0); a.add(2.0); a.add(4.0);
let b: ArrayList<double> = new ArrayList<double>();
b.add(2.0); b.add(3.0);

let u: ArrayList<double> = setUnion(a, b);        // [1, 2, 3, 4]
let i: ArrayList<double> = setIntersection(a, b); // [2]
let d: ArrayList<double> = setDifference(a, b);   // [1, 4]
let nth: double = nthElement(a, 1);               // 2.0
```

## Notes

- Inputs must be sorted ascending; results are deduplicated.
- `includes(a, b)` reports whether every element of `b` is in `a` (an empty `b` is a subset).
- `nthElement` returns `0.0` for an empty list and clamps out-of-range `n`.
- All operations are typed for `double` only.
