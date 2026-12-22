# Automatic Differentiation

Titrate ships a small automatic differentiation (autodiff) library in
`lib/tt/autodiff/`. It computes exact derivatives of numeric expressions,
either by recording a computation graph and walking it backwards
(**reverse mode**) or by carrying a derivative alongside each value
(**forward mode**). Values are 1-D `ArrayList<double>` vectors; a scalar is
just a length-1 vector, so the same code handles single numbers and elementwise
vectors.

| File | Purpose |
|---|---|
| `Tape.tr` | Reverse-mode tape: `Node`, `Edge`, `Tape` |
| `Ops.tr` | Differentiable operations over tape nodes |
| `Forward.tr` | Forward-mode dual numbers: `Dual` and operations |
| `Dense.tr` | A dense layer, MSE loss, and one SGD step |

Both modes expose the same op set, so you can switch modes without changing
the math you write.

## The tape model

Reverse mode records every operation on a `Tape`. Each recorded value is a
`Node`:

- `id` — position on the tape.
- `value` — the output values (length 1 for a scalar, `n` for a vector).
- `grad` — accumulated gradient, same shape as `value`, initially zeros.
- `edges` — one `Edge` per parent input.

An `Edge` stores, per parent element, the local partial derivative
(`partial`) and the output element that element feeds (`outIndex`). That single
representation covers elementwise ops and reductions: a reduction just points
every parent element at output 0.

You seed the tape with leaves:

```titrate
import tt::autodiff::Tape;

let t: Tape = new Tape();
let x: Node = t.scalar(2.0);       // length-1 leaf
let v: Node = t.vector(vec);       // n-element leaf from an ArrayList<double>
```

`backward(root)` seeds the root gradient with ones and then accumulates
gradients in reverse topological order using the chain rule. After it runs,
read each leaf's gradient from `node.grad`:

```titrate
import tt::autodiff::Tape;
import tt::autodiff::Ops;

let t: Tape = new Tape();
let x: Node = t.scalar(2.0);
let y: Node = Ops.mul(t, x, x);    // y = x^2
let z: Node = Ops.exp(t, y);       // z = e^(x^2)
t.backward(z);
let dzdx: double = x.grad.get(0);  // e^(x^2) * 2x
```

Gradients accumulate across passes. Call `zeroGrad()` to reset every recorded
gradient before a fresh backward pass, or build a new `Tape` per step (the
training tests do the latter to keep the graph small).

## Reverse mode

The `Ops` module pushes the local derivatives onto the tape as it computes each
result:

```titrate
import tt::autodiff::Tape;
import tt::autodiff::Ops;

let t: Tape = new Tape();
let w: Node = t.vector(weights);   // ArrayList<double>
let x: Node = t.vector(inputs);
let dot: Node = Ops.sum(t, Ops.mul(t, w, x));
t.backward(dot);
// w.grad[i] == inputs[i] and x.grad[i] == weights[i]
```

## Forward mode

Forward mode uses dual numbers. A `Dual` carries `value` and `deriv` vectors;
`deriv` is the derivative in one seed direction. Seed the variable you are
differentiating with `dual(v)` (derivative 1) and treat everything else as
`constant(v)` (derivative 0). `dualVector(v, d)` seeds an explicit direction,
which is how you compute a directional derivative of a vector expression.

```titrate
import tt::autodiff::Forward;

let out: Dual = Forward.exp(Forward.dual(0.5));
let value: double = out.value.get(0);   // e^0.5
let deriv: double = out.deriv.get(0);   // e^0.5
```

Forward mode costs one pass per input direction; reverse mode costs one
backward pass for all inputs. Use forward mode for few inputs, reverse mode for
many.

## The op set

Both `Ops` (reverse) and `Forward` (forward) provide the same operations.

| Op | Form | Notes |
|---|---|---|
| `add` | binary | `d/da = 1`, `d/db = 1` |
| `sub` | binary | `d/da = 1`, `d/db = -1` |
| `mul` | binary | `d/da = b`, `d/db = a` |
| `div` | binary | `d/da = 1/b`, `d/db = -a/b^2` |
| `neg` | unary | `d/da = -1` |
| `pow` | binary | `d/da = b·a^(b-1)`, `d/db = a^b·ln(a)` |
| `exp` | unary | `d/da = e^a` |
| `log` | unary | `d/da = 1/a` |
| `sqrt` | unary | `d/da = 1/(2√a)` |
| `sin` | unary | `d/da = cos(a)` |
| `cos` | unary | `d/da = -sin(a)` |
| `tanh` | unary | `d/da = 1 - tanh(a)^2` |
| `relu` | unary | `d/da = 1` if `a > 0`, else `0` |
| `sum` | reduction | each input element gets gradient 1 |
| `mean` | reduction | each input element gets gradient `1/n` |

Domain caveats follow from the formulas: `log` and `sqrt` need positive inputs,
and `pow` with a variable exponent needs a positive base because of `ln(a)`.
`relu` is not differentiable at 0; it takes the `0` branch there.

## Dense layer and SGD

`Dense.tr` builds a single linear unit `y = sum(w * x) + b` on top of the tape.
The weights and bias are tape leaves, so `backward` fills their gradients and
`sgdStep` applies the update `w -= lr * grad`.

```titrate
import tt::autodiff::Tape;
import tt::autodiff::Ops;
import tt::autodiff::Dense;
import tt::util::ArrayList;

let w: ArrayList<double> = new ArrayList<double>();
w.add(0.2);
let t: Tape = new Tape();
let layer: Dense = new Dense(t, w, -0.5);   // weights, bias

let x: Node = t.vector(inputs);
let pred: Node = layer.forward(t, x);       // or layer.forwardRelu(t, x)
let loss: Node = mseLoss(t, pred, target);
t.backward(loss);
layer.sgdStep(0.05);                        // updates layer.weights and layer.bias
```

`mseLoss(t, pred, target)` is the squared error `(pred - target)^2`. A training
loop typically builds a fresh `Tape` and `Dense` per step from the previous
weights so the recorded graph never grows, then reads `weights.value` and
`bias.value` back out.

## Numerical verification

The autodiff tests live in `tests/stdlib/src/tests/autodiff/` (`test_reverse.tr`,
`test_forward.tr`, `test_training.tr`). Every op's derivative is checked two
ways:

- **Analytic derivative** — a hand-written formula for the same function.
- **Central finite difference** — `(f(x + h) - f(x - h)) / (2h)` with
  `h = 1e-6`, evaluated by running the op on perturbed inputs.

The two candidate values are compared with a relative tolerance:

```titrate
fn close(a: double, b: double): bool {
    let diff: double = Math.abs(a - b);
    let scale: double = Math.max(1.0, Math.max(Math.abs(a), Math.abs(b)));
    return diff <= 1e-6 * scale;
}
```

So a match means `|a - b| <= 1e-6 * max(1, |a|, |b|)`. The analytic check
catches a wrong partial derivative; the finite difference catches a formula
that is self-consistent but wrong. `h = 1e-6` balances truncation error (too
large `h`) against floating-point cancellation (too small `h`), so the
comparison is a sanity check, not a proof of exactness. Reductions (`sum`,
`mean`) are checked against their exact gradients directly, and the training
test checks that one SGD step lowers the loss and that the loop converges to
the target weights.
