# weightedsampler

The `tt.random.WeightedSampler<T>` class picks a value with probability proportional to its weight. It builds a cumulative-weight table once, then draws deterministically from a caller-supplied seed using a small LCG. Entries with weight `<= 0` are dropped.

```titrate
import tt.random.WeightedSampler;
```

## API

| Signature | Description |
|-----------|-------------|
| `new WeightedSampler<T>(values: ArrayList<T>, weights: ArrayList<int>)` | Build from values and weights. |
| `size(): int` | Number of retained entries (positive weights only). |
| `totalWeight(): long` | Sum of retained weights. |
| `isEmpty(): bool` | True when nothing can be sampled. |
| `sample(seed: long): T` | Draw one value for the given seed; `null` when empty. |

## Example

```titrate
import tt.random.WeightedSampler;
import tt.util.ArrayList;

let values = new ArrayList<string>();
values.add("a"); values.add("b"); values.add("c");
let weights = new ArrayList<int>();
weights.add(1); weights.add(2); weights.add(3);

let sampler = new WeightedSampler<string>(values, weights);
io::println(Long.toString(sampler.totalWeight())); // 6
let pick = sampler.sample(0L);                     // same seed -> same pick
```

## Notes

- Values are paired with weights up to the shorter of the two lists; extra items are ignored.
- Zero or negative weights are dropped, so `size()` may be smaller than the input.
- `sample` is deterministic for a given seed; the same seed always returns the same value.
- When empty, `sample` returns `null`.
