# Bootstrap

Bootstrap resampling and inference for `ArrayList<double>` samples.

```titrate
import tt::statistics::Bootstrap;
```

## API

| Signature | Description |
|---|---|
| `bootstrapSample(data: ArrayList<double>): ArrayList<double>` | One resample with replacement, same size as the input. |
| `bootstrapCI(statistic: fn(ArrayList<double>): double, data: ArrayList<double>, nBoot: int, alpha: double): ArrayList<double>` | Percentile confidence interval `[lower, upper]`. |
| `bootstrapBCa(statistic: fn(ArrayList<double>): double, data: ArrayList<double>, nBoot: int, alpha: double): ArrayList<double>` | Bias-corrected and accelerated interval. |
| `bootstrapTest(statistic: fn(ArrayList<double>): double, data1: ArrayList<double>, data2: ArrayList<double>, nBoot: int): double` | Two-sided p-value for equal distributions. |

## Example

```titrate
import tt::statistics::Bootstrap;
import tt::statistics::Statistics;
import tt::util::ArrayList;

let data: ArrayList<double> = new ArrayList<double>();
data.add(1.0); data.add(2.0); data.add(3.0); data.add(4.0);

let mean: fn(ArrayList<double>): double = fn(xs: ArrayList<double>): double {
    return Statistics.mean(xs);
};
let ci: ArrayList<double> = bootstrapCI(mean, data, 500, 0.05);
io::println(Double.toString(ci.get(0)));
io::println(Double.toString(ci.get(1)));
```

## Notes

- Uses `tt::random::Random`, so results vary between runs.
- Empty data or `nBoot <= 0` returns `[0.0, 0.0]` from the interval functions.
- `bootstrapTest` returns 1.0 for empty samples and pools both samples under the null hypothesis.
- BCa uses a jackknife acceleration estimate and an inverse-normal approximation.
- Interval indices are clamped to the sorted bootstrap sample.
