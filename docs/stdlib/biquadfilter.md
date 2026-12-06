# BiquadFilter

Direct-form I biquad filter with RBJ low-pass coefficient design.

```titrate
import tt::audio::BiquadFilter;
```

## API

| Signature | Description |
|---|---|
| `BiquadFilter.init()` | Identity filter (`b0 = 1`, other coefficients 0). |
| `reset(): void` | Clear the delay-line state. |
| `setLowPass(sampleRate: double, cutoff: double, q: double): void` | Compute low-pass coefficients (normalized by a0). |
| `process(sample: double): double` | Filter one sample and advance state. |
| `processAll(buffer: ArrayList<double>): ArrayList<double>` | Filter a whole buffer into a new list. |

The coefficients `b0`, `b1`, `b2`, `a1`, `a2` are public fields.

## Example

```titrate
import tt::audio::BiquadFilter;
import tt::util::ArrayList;

let lp: BiquadFilter = new BiquadFilter();
lp.setLowPass(48000.0, 1000.0, 0.7071067811865476);

let input: ArrayList<double> = new ArrayList<double>();
input.add(1.0); input.add(0.0); input.add(0.0);
let out: ArrayList<double> = lp.processAll(input);
io::println(Double.toString(out.get(0)));   // first low-pass output

lp.reset();
io::println(Double.toString(lp.process(1.0)));
```

## Notes

- Coefficients follow the RBJ cookbook and are divided by `a0`; only low-pass design is provided.
- Invalid `sampleRate` or `cutoff` (<= 0) leaves the filter unchanged; `q <= 0` uses 1/sqrt(2).
- `cutoff` is clamped just below Nyquist (`sampleRate / 2`).
- Delay-line state (`x1`, `x2`, `y1`, `y2`) persists between `process` calls; call `reset()` to clear it.
- `processAll` returns a new list and advances the same filter state.
