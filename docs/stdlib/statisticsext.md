# statisticsext

The `tt.datascience.StatisticsExt` module provides `StatisticsExt`, descriptive statistics and correlation over `ArrayList<double>` samples. Percentiles use linear interpolation between sorted order statistics.

```titrate
import tt::datascience::StatisticsExt;
```

## API

| Signature | Description |
|---|---|
| `mean(values: ArrayList<double>): double` | Arithmetic mean; `0.0` when empty. |
| `populationVariance(values: ArrayList<double>): double` | Variance dividing by n. |
| `sampleVariance(values: ArrayList<double>): double` | Unbiased variance dividing by n-1; `0.0` for fewer than 2 values. |
| `percentile(values: ArrayList<double>, p: double): double` | Interpolated percentile for `p` in 0..100, clamped to the data range. |
| `median(values: ArrayList<double>): double` | Shorthand for `percentile(values, 50.0)`. |
| `correlation(xs: ArrayList<double>, ys: ArrayList<double>): double` | Pearson correlation over the overlapping prefix; `0.0` when a side is flat. |

## Example

```titrate
let s: StatisticsExt = new StatisticsExt();
let values: ArrayList<double> = new ArrayList<double>();
values.add(1.0); values.add(2.0); values.add(3.0); values.add(4.0);

io::println(Double.toString(s.mean(values)));              // 2.5
io::println(Double.toString(s.populationVariance(values))); // 1.25
io::println(Double.toString(s.median(values)));            // 2.5
io::println(Double.toString(s.percentile(values, 25.0)));  // 1.75

let ys: ArrayList<double> = new ArrayList<double>();
ys.add(2.0); ys.add(4.0); ys.add(6.0); ys.add(8.0);
io::println(Double.toString(s.correlation(values, ys)));   // 1.0
```

## Notes

- `percentile` sorts a copy, so the input list is not modified.
- A percentile outside 0..100 is clamped rather than rejected.
- Correlation returns `0.0` for empty input or a constant series, where the coefficient is undefined.
