# specialext

The `tt.math.SpecialExt` module wraps and combines the core `erf` and `gamma` functions.

```titrate
import tt::math::SpecialExt;
```

## API

| Signature | Description |
|---|---|
| `erfExt(x: double): double` | Error function. |
| `erfcExt(x: double): double` | Complementary error function. |
| `gammaExt(x: double): double` | Gamma function. |
| `lgammaExt(x: double): double` | Log-gamma function. |
| `normalCdf(x: double): double` | Standard normal CDF: `0.5 * (1 + erf(x / sqrt(2)))`. |
| `gammaFactorial(n: int): double` | `n!` through `gamma(n + 1)`; NaN for negative `n`. |
| `betaExt(a: double, b: double): double` | Beta function `gamma(a) * gamma(b) / gamma(a + b)`. |
| `erfSeries(values: ArrayList<double>): ArrayList<double>` | Elementwise `erf`; input is not modified. |
| `gammaSeries(values: ArrayList<double>): ArrayList<double>` | Elementwise `gamma`; input is not modified. |

## Example

```titrate
io::println(Double.toString(erfExt(0.0)));        // 0.0
io::println(Double.toString(normalCdf(0.0)));     // 0.5
io::println(Double.toString(gammaFactorial(5)));  // 120.0
io::println(Double.toString(betaExt(2.0, 3.0)));  // 1/12

let values: ArrayList<double> = new ArrayList<double>();
values.add(0.0); values.add(1.0); values.add(2.0);
let gammas: ArrayList<double> = gammaSeries(values);
```

## Notes

- Results inherit the accuracy of the underlying `Math` implementations, so values are approximate.
- `gammaFactorial` returns `Math.NAN()` for negative inputs rather than throwing.
