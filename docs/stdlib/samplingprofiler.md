# samplingprofiler

The `tt.profile.SamplingProfiler` class tallies stack-frame samples from a list of strings. Identical frames accumulate a count, and insertion order is preserved for a stable report.

```titrate
import tt.profile.SamplingProfiler;
```

## API

| Signature | Description |
|-----------|-------------|
| `new SamplingProfiler()` | Create an empty profiler. |
| `add(frame: string): void` | Tally one frame sample. |
| `addAll(samples: ArrayList<string>): void` | Tally every frame in `samples`. |
| `count(frame: string): int` | Sample count for one frame (0 when unseen). |
| `frameCount(): int` | Number of distinct frames. |
| `totalSamples(): int` | Total samples across all frames. |
| `sortedFrames(): ArrayList<string>` | Frames by descending count, ties by name. |
| `hottest(): string` | Hottest frame name, or `""` when empty. |
| `report(): string` | One `"<frame> <count>"` line per frame, hottest first. |

## Example

```titrate
import tt.profile.SamplingProfiler;
import tt.util.ArrayList;

let prof = new SamplingProfiler();
let samples = new ArrayList<string>();
samples.add("main"); samples.add("run"); samples.add("run"); samples.add("parse");
prof.addAll(samples);

io::println(prof.hottest());                     // run
io::println(Integer.toString(prof.totalSamples())); // 4
io::println(prof.report());
```

## Notes

- `hottest` and `report` run through `sortedFrames`, which is O(n^2) in distinct frames.
- `counts` and `order` are public; direct mutation bypasses the bookkeeping.
