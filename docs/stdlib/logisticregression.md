# logisticregression

The `tt.ml.LogisticRegression` module provides `LogisticRegression`, a binary classifier trained by batch gradient descent with a stable sigmoid.

```titrate
import tt::ml::LogisticRegression;
```

## API

| Signature | Description |
|---|---|
| `fn init(inputSize: int, lr: double, epochCount: int)` | Create a model with the given feature count, learning rate, and epochs. |
| `fit(x: ArrayList<ArrayList<double>>, y: ArrayList<int>): void` | Train on feature rows `x` and 0/1 labels `y`. |
| `probability(row: ArrayList<double>): double` | Predicted probability of class 1; `0.5` before a successful fit. |
| `predict(row: ArrayList<double>): int` | Class label (`1` when probability >= 0.5, else `0`); `0` before fit. |

Fields: `numFeatures`, `learningRate`, `epochs`, `weights`, `bias`, `fitted`.

## Example

```titrate
let x: ArrayList<ArrayList<double>> = new ArrayList<ArrayList<double>>();
let y: ArrayList<int> = new ArrayList<int>();
var i: int = 0;
while (i < 4) {
    let row: ArrayList<double> = new ArrayList<double>();
    row.add(i as double);
    x.add(row);
    y.add(i < 2 ? 0 : 1);
    i = i + 1;
}

let model: LogisticRegression = new LogisticRegression(1, 0.5, 200);
model.fit(x, y);
let probe: ArrayList<double> = new ArrayList<double>();
probe.add(3.0);
io::println(Integer.toString(model.predict(probe)));       // 1
io::println(Double.toString(model.probability(probe)));    // > 0.5
```

## Notes

- Labels must be `0` or `1`; other labels and rows shorter than `numFeatures` are skipped.
- Training is deterministic: zero initialization, no shuffling, no regularization.
- If no usable samples remain, `fitted` stays false and predictions fall back to the defaults.
