# optimizers

The `tt.ml.Optimizers` module provides `SGDUpdater` and `AdamUpdater`, update rules over a flat `ArrayList<double>` of parameters and gradients.

```titrate
import tt::ml::Optimizers;
```

## API

### SGDUpdater

| Signature | Description |
|---|---|
| `fn init(lr: double, mom: double)` | Create an SGD updater with learning rate `lr` and momentum `mom`. |
| `step(params: ArrayList<double>, grads: ArrayList<double>): void` | Update velocity, then `params` in place. |

Fields: `learningRate`, `momentum`, `velocity`.

### AdamUpdater

| Signature | Description |
|---|---|
| `fn init(lr: double)` | Create an Adam updater; `beta1 = 0.9`, `beta2 = 0.999`, `epsilon = 1e-8`. |
| `step(params: ArrayList<double>, grads: ArrayList<double>): void` | Increment the step count and apply the bias-corrected update in place. |

Fields: `learningRate`, `beta1`, `beta2`, `epsilon`, `t`, `m`, `v`.

## Example

```titrate
let params: ArrayList<double> = new ArrayList<double>();
params.add(1.0);
params.add(2.0);
let grads: ArrayList<double> = new ArrayList<double>();
grads.add(0.5);
grads.add(0.5);

let sgd: SGDUpdater = new SGDUpdater(0.1, 0.9);
sgd.step(params, grads);

let adam: AdamUpdater = new AdamUpdater(0.01);
adam.step(params, grads);
io::println(Integer.toString(adam.t));  // 1
```

## Notes

- Both updaters mutate `params` in place and process only up to `min(params.size(), grads.size())`.
- State buffers (`velocity`, `m`, `v`) grow to the number of parameters seen.
- Adam's step counter `t` starts at 0 and increments on every `step`.
