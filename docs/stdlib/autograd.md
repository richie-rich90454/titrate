# Autograd

Reverse-mode automatic differentiation over scalar nodes. A computation graph
is built from `Scalar` values with `scalarAdd` and `scalarMul`; `scalarBackward`
then accumulates gradients on every node.

```titrate
import tt::ml::Autograd;
```

## API

| Type | Member | Signature | Description |
|------|--------|-----------|-------------|
| `Scalar` | `init` | `init(v: double)` | Create a leaf with value `v` |
| top-level | `scalar` | `scalar(v: double): Scalar` | Convenience constructor |
| top-level | `scalarAdd` | `scalarAdd(a: Scalar, b: Scalar): Scalar` | Build an addition node |
| top-level | `scalarMul` | `scalarMul(a: Scalar, b: Scalar): Scalar` | Build a multiplication node |
| top-level | `scalarBackward` | `scalarBackward(root: Scalar): void` | Backpropagate from `root` |

`Scalar` exposes public fields `value`, `grad`, `visited`, `parents`, and
`localGrads`.

## Example

```titrate
import tt::ml::Autograd;

let x = scalar(2.0);
let w = scalar(3.0);
let b = scalar(1.0);

let y = scalarAdd(scalarMul(x, w), b);  // y = x*w + b = 7
scalarBackward(y);

io::println(Double.toString(y.value));  // 7.0
io::println(Double.toString(x.grad));   // 3.0
io::println(Double.toString(w.grad));   // 2.0
io::println(Double.toString(b.grad));   // 1.0
```

## Notes

- Gradients accumulate: using a node in several places sums its contributions
  (for example `scalarMul(s, s)` yields `2s`).
- `scalarBackward` seeds `root.grad` with 1.0 and resets the `visited` flags it
  uses for topological ordering; existing gradients on other nodes are added to,
  not cleared.
- Only addition and multiplication are differentiated; there are no unary
  activation or division nodes in this module.
