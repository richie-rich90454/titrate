# Activation

Stateless neural-network activation functions and their derivatives, shared by
the ML modules. Each function is a top-level `fn` operating on scalars or
`ArrayList<double>`.

```titrate
import tt::ml::Activation;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `relu` | `relu(x: double): double` | Rectified linear unit, `max(0, x)` |
| `reluDerivative` | `reluDerivative(x: double): double` | 1 when `x > 0`, else 0 |
| `sigmoid` | `sigmoid(x: double): double` | Logistic function |
| `sigmoidDerivative` | `sigmoidDerivative(x: double): double` | `s(x) * (1 - s(x))` |
| `tanh` | `tanh(x: double): double` | Hyperbolic tangent |
| `tanhDerivative` | `tanhDerivative(x: double): double` | `1 - tanh(x)^2` |
| `softmax` | `softmax(inputs: ArrayList<double>): ArrayList<double>` | Normalized exponentials |
| `softmaxDerivative` | `softmaxDerivative(inputs: ArrayList<double>, upstream: ArrayList<double>): ArrayList<double>` | Jacobian-vector product |

## Example

```titrate
import tt::ml::Activation;
import tt::util::ArrayList;

let scores = new ArrayList<double>();
scores.add(1.0);
scores.add(2.0);
scores.add(3.0);

let probs = Activation.softmax(scores);      // sums to 1.0
let grad = Activation.softmaxDerivative(scores, probs);

io::println(Double.toString(Activation.sigmoid(0.0)));       // 0.5
io::println(Double.toString(Activation.relu(-2.0)));         // 0.0
io::println(Double.toString(Activation.tanhDerivative(0.0)));// 1.0
```

## Notes

- `sigmoid` clamps to exactly `1.0` above `x = 500` and `0.0` below `x = -500`
  to avoid overflow in `exp`.
- `softmax` subtracts the maximum input before exponentiating for numerical
  stability, so large inputs do not overflow.
- `softmaxDerivative` treats `upstream` as the incoming gradient and returns
  `p_i * (u_i - dot(p, u))`; missing `upstream` entries are treated as 0.
- All functions are pure and allocate a new list rather than mutating inputs.
