# randomext2

The `tt.math.RandomExt2` module provides deterministic seeded pseudo-random helpers based on the Park-Miller LCG.

```titrate
import tt::math::RandomExt2;
```

## API

| Signature | Description |
|---|---|
| `lcgNext(state: long): long` | One Park-Miller step modulo 2^31 - 1. |
| `normalizeSeed(seed: long): long` | Map any seed into the valid 1..2147483646 range. |
| `lcgDouble(state: long): double` | Next uniform value in (0, 1) for a state. |
| `lcgInt(state: long, bound: int): int` | Uniform integer in [0, bound); `0` when `bound <= 0`. |
| `lcgSeries(seed: long, count: int): ArrayList<double>` | Generate `count` successive values in (0, 1) from a seed. |

## Example

```titrate
let state: long = normalizeSeed(42L);
let value: double = lcgDouble(state);
let next: long = lcgNext(state);

let series: ArrayList<double> = lcgSeries(42L, 5);
let again: ArrayList<double> = lcgSeries(42L, 5);  // same seed, same values
let pick: int = lcgInt(state, 10);                 // 0..9
io::println(Integer.toString(series.size()));      // 5
```

## Notes

- The generator is fully deterministic: the same seed always produces the same sequence.
- It is not cryptographic; do not use it for keys or security-sensitive choices.
- Pass states through `normalizeSeed` (or derive them with `lcgNext`) to stay in the valid range.
