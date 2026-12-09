# timerext

The `tt.profile.TimerExt` class is a named lap timer driven by timestamps the caller supplies. It never reads a clock itself, so it stays deterministic in tests.

```titrate
import tt.profile.TimerExt;
```

## API

| Signature | Description |
|-----------|-------------|
| `new TimerExt(startTime: long)` | Create a timer anchored at `startTime`. |
| `lap(name: string, now: long): long` | Record a named lap; returns time since the previous lap. |
| `elapsed(now: long): long` | Time since the timer was started. |
| `lapCount(): int` | Number of recorded laps. |
| `totalLaps(): long` | Sum of all recorded lap durations. |
| `lapTime(name: string): long` | Duration of the first lap with `name`, or `-1`. |
| `slowest(): string` | Name of the longest lap, or `""` when there are none. |

## Example

```titrate
import tt.profile.TimerExt;

let timer = new TimerExt(1000L);
timer.lap("parse", 1100L);     // 100
timer.lap("compile", 1400L);   // 300
timer.lap("run", 1450L);       // 50

io::println(Long.toString(timer.totalLaps()));   // 450
io::println(timer.slowest());                    // compile
io::println(Long.toString(timer.elapsed(2000L))); // 1000
```

## Notes

- All time values are `long` in whatever unit the caller passes (typically milliseconds).
- `lapTime` returns the first matching lap, not the total for that name.
- `slowest` breaks ties by keeping the earliest longest lap.
