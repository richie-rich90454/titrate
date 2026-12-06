# linearregression

The `tt.ml.LinearRegression` module provides `LinearRegression`, a multivariate least-squares fit solved in closed form via the normal equations.

```titrate
import tt::ml::LinearRegression;
```

## API

| Signature | Description |
|---|---|
| `fn init(inputSize: int)` | Create a model for `inputSize` features; a negative size is treated as 0. |
| `fit(x: ArrayList<ArrayList<double>>, y: ArrayList<double>): void` | Fit weights and intercept on feature rows `x` against targets `y`. |
| `predict(row: ArrayList<double>): double` | Predict for one feature row; returns `0.0` before a successful fit. |

Fields: `numFeatures`, `weights`, `intercept`, `fitted`.

## Example

```titrate
let x: ArrayList<ArrayList<double>> = new ArrayList<ArrayList<double>>();
let y: ArrayList<double> = new ArrayList<double>();
// y = 1 + 2*a
let a: ArrayList<double> = new ArrayList<double>();
a.add(0.0);
x.add(a);
y.add(1.0);
let b: ArrayList<double> = new ArrayList<double>();
b.add(1.0);
x.add(b);
y.add(3.0);

let model: LinearRegression = new LinearRegression(1);
model.fit(x, y);
io::println(Double.toString(model.predict(b)));  // ~3.0
io::println(Boolean.toString(model.fitted));      // true
```

## Notes

- Fit is O(n*d^2 + d^3), predict O(d); no regularization is applied.
- Rows shorter than `numFeatures` are skipped; if no usable samples remain, `fitted` stays false.
- Near-singular pivots produce zero coefficients instead of an error.
