# dspchain

The `tt.audio.DspChain` module provides `DspChain`, a serial chain of gain and one-pole low-pass stages over `ArrayList<double>`, with no native calls.

```titrate
import tt::audio::DspChain;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty (identity) chain. |
| `size(): int` | Number of stages. |
| `addStage(gain: double, alpha: double): void` | Append a stage; `alpha` is clamped to `[0, 1]`. |
| `addGain(gain: double): void` | Append a pure gain stage (`alpha = 1`). |
| `addLowPass(alpha: double): void` | Append a one-pole low-pass stage (`gain = 1`). |
| `reset(): void` | Clear the filter state of every stage. |
| `processSample(sample: double): double` | Run one sample through all stages. |
| `process(buffer: ArrayList<double>): ArrayList<double>` | Run a whole buffer through the chain. |

Fields `gains`, `alphas`, and `states` are public.

## Example

```titrate
let chain: DspChain = new DspChain();
chain.addGain(2.0);
chain.addLowPass(0.5);

let input: ArrayList<double> = new ArrayList<double>();
input.add(1.0);
input.add(1.0);
let out: ArrayList<double> = chain.process(input);  // [1.0, 1.5]

chain.reset();
let fresh: double = chain.processSample(0.0);        // 0.0
```

## Notes

- An empty chain is the identity.
- Stages are stateful: output depends on earlier samples until `reset` is called.
- Each low-pass stage is a one-pole filter `y = state + alpha * (target - state)`.
