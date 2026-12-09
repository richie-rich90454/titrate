# RunningStats

Streaming mean and variance using Welford's algorithm. An accumulator folds in one sample at a time and can be merged with another accumulator.

```titrate
import tt.statistics.RunningStats;
```

## API

| Signature | Description |
|---|---|
| `RunningStats.init()` | Create an empty accumulator. |
| `RunningStats.count: int` | Number of samples seen. |
| `RunningStats.mean: double` | Running mean. |
| `RunningStats.m2: double` | Sum of squared deviations from the mean. |
| `RunningStats.samples(): int` | Number of samples seen. |
| `RunningStats.update(x: double): void` | Fold one value in; `O(1)`. |
| `RunningStats.merge(other: RunningStats): void` | Merge another accumulator (Chan et al.); `O(1)`. |
| `RunningStats.variance(): double` | Unbiased sample variance; `0.0` when `count < 2`. |
| `RunningStats.populationVariance(): double` | Population variance; `0.0` when `count < 1`. |
| `RunningStats.stddev(): double` | Sample standard deviation. |
| `runningStats(data: ArrayList<double>): RunningStats` | Build an accumulator from a list; `O(n)`. |

## Example

```titrate
let d: ArrayList<double> = new ArrayList<double>();
d.add(2.0); d.add(4.0); d.add(4.0); d.add(4.0);
d.add(5.0); d.add(5.0); d.add(7.0); d.add(9.0);

let rs: RunningStats = runningStats(d);
let n: int = rs.samples();                 // 8
let avg: double = rs.mean;                 // 5.0
let sampleVar: double = rs.variance();     // 32 / 7
let popVar: double = rs.populationVariance(); // 4.0

let a: RunningStats = new RunningStats();
a.update(1.0); a.update(2.0); a.update(3.0);
let b: RunningStats = new RunningStats();
b.update(4.0); b.update(5.0); b.update(6.0);
a.merge(b);                               // mean 3.5, variance 3.5
```

## Notes

- `merge` ignores an empty `other` and adopts its state when the receiver is empty.
- `stddev()` is the square root of the unbiased sample variance.
- The accumulator uses constant space regardless of sample count.
