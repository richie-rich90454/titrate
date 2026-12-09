# QuantileExt

Quantile, median and percentile with linear interpolation over a list of doubles.

```titrate
import tt.statistics.QuantileExt;
```

## API

| Signature | Description |
|---|---|
| `quantileSorted(sorted: ArrayList<double>, q: double): double` | Quantile on already sorted data; `q` is clamped to `[0, 1]`. |
| `quantile(data: ArrayList<double>, q: double): double` | Sort a copy, then compute the quantile. |
| `median(data: ArrayList<double>): double` | Median, equivalent to `quantile(data, 0.5)`. |
| `percentile(data: ArrayList<double>, p: double): double` | Percentile for `p` in `[0, 100]`, equivalent to `quantile(data, p / 100.0)`. |

## Example

```titrate
let d: ArrayList<double> = new ArrayList<double>();
d.add(4.0); d.add(1.0); d.add(3.0); d.add(2.0);

let med: double = median(d);          // 2.5
let q25: double = quantile(d, 0.25);   // 1.75
let p75: double = percentile(d, 75.0); // 3.25

let sorted: ArrayList<double> = new ArrayList<double>();
sorted.add(1.0); sorted.add(2.0); sorted.add(3.0); sorted.add(4.0);
let same: double = quantileSorted(sorted, 0.5); // 2.5
```

## Notes

- Interpolation is `lo + frac * (hi - lo)` at position `q * (n - 1)`.
- An empty list returns `0.0`; a single element returns that element.
- `q` values below `0.0` or above `1.0` are clamped.
- `quantile`, `median` and `percentile` copy and insertion-sort the data, costing `O(n^2)` time and `O(n)` space; `quantileSorted` is `O(1)`.
- The input list is never mutated.
