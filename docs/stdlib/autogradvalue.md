# autogradvalue

The `tt.ml.AutogradValue` module provides `AutogradValue`, a scalar autograd node that records `add` and `mul` operations and computes gradients with reverse-mode `backward`.

```titrate
import tt::ml::AutogradValue;
```

## API

| Signature | Description |
|---|---|
| `fn init(v: double)` | Create a leaf node with value `v` and zero gradient. |
| `add(other: AutogradValue): AutogradValue` | New node for `this + other`, recording both parents. |
| `mul(other: AutogradValue): AutogradValue` | New node for `this * other`, recording both parents. |
| `backward(): void` | Reverse-mode pass over the subgraph; sets this node's grad to 1 and accumulates into ancestors. |
| `zeroGrad(): void` | Clear gradients on this node and all ancestors. |

Fields `value`, `grad`, `visited`, `parents`, and `localGrads` are public.

## Example

```titrate
// z = x*x + x, so dz/dx = 2x + 1 = 5 at x = 2.
let x: AutogradValue = new AutogradValue(2.0);
let sq: AutogradValue = x.mul(x);
let z: AutogradValue = sq.add(x);
z.backward();

io::println(Double.toString(z.value));  // 6.0
io::println(Double.toString(x.grad));   // 5.0, both paths accumulate
z.zeroGrad();
```

## Notes

- Only `add` and `mul` are differentiable; there is no subtraction, division, or activation node.
- `backward` sets the output gradient to 1.0 and adds into existing parent gradients, so call `zeroGrad` between passes.
- A shared node accumulates gradient from every path, as expected for reverse-mode differentiation.
