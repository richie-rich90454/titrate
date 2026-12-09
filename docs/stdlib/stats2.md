# stats2

The `tt.math.Stats2` module provides descriptive statistics as top-level functions over `ArrayList<double>` samples.

```titrate
import tt::math::Stats2;
```

## API

| Signature | Description |
|---|---|
| `sum(values: ArrayList<double>): double` | Kahan-compensated sum; `0.0` when empty. |
| `mean(values: ArrayList<double>): double` | Arithmetic mean; `0.0` when empty. |
| `min(values: ArrayList<double>): double` | Smallest value; `0.0` when empty. |
| `max(values: ArrayList<double>): double` | Largest value; `0.0` when empty. |
| `range(values: ArrayList<double>): double` | `max - min`; `0.0` for empty or singleton. |
| `variance(values: ArrayList<double>): double` | Population variance. |
| `sampleVariance(values: ArrayList<double>): double` | Bessel-corrected sample variance; `0.0` below two values. |
| `stdDev(values: ArrayList<double>): double` | Population standard deviation. |
| `sampleStdDev(values: ArrayList<double>): double` | Sample standard deviation. |
| `rms(values: ArrayList<double>): double` | Root mean square; `0.0` when empty. |
| `median(values: ArrayList<double>): double` | Median; sorts a copy, leaving the input unchanged. |

## Example

```titrate
let values: ArrayList<double> = new ArrayList<double>();
values.add(1.0); values.add(2.0); values.add(3.0); values.add(4.0);

io::println(Double.toString(Stats2.sum(values)));             // 10.0
io::println(Double.toString(Stats2.mean(values)));            // 2.5
io::println(Double.toString(Stats2.variance(values)));        // 1.25
io::println(Double.toString(Stats2.sampleVariance(values)));  // 1.666...
io::println(Double.toString(Stats2.median(values)));          // 2.5
```

## Notes

- Empty samples return `0.0` from every function rather than throwing.
- `median` copies before sorting, so it never reorders the caller's list.
- `min` and `max` return `0.0` for empty input, indistinct from a real zero.
