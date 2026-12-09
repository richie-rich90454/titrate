# Cron

Tick-driven schedule model. Jobs are names mapped to tick intervals; `due()` reports the jobs whose interval divides the current tick.

```titrate
import tt::platform::Cron;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `Cron.init` | `init(startTick: int)` | Create a schedule at a starting tick |
| `Cron.advance` | `advance(): int` | Increment the tick and return it |
| `Cron.current` | `current(): int` | Current tick |
| `Cron.every` | `every(interval: int): bool` | Whether the tick is a multiple of `interval` |
| `Cron.schedule` | `schedule(name: string, interval: int): bool` | Add a job; rejects duplicates and non-positive intervals |
| `Cron.intervalOf` | `intervalOf(name: string): int` | A job's interval, or `0` if unknown |
| `Cron.due` | `due(): ArrayList<string>` | Jobs due at the current tick |
| `Cron.jobCount` | `jobCount(): int` | Number of scheduled jobs |

Public field: `tick: int`.

## Example

```titrate
let c: Cron = new Cron(0);
c.schedule("hourly", 2);
c.schedule("daily", 3);

c.advance();                    // tick 1
c.advance();                    // tick 2
let atTwo: ArrayList<string> = c.due();   // ["hourly"]
c.advance();                    // tick 3
let atThree: ArrayList<string> = c.due(); // ["daily"]
```

## Notes

- `every(0)` and scheduling with interval `<= 0` are rejected (`false`).
- A job is due when `tick % interval == 0`.
- This is a deterministic model, not a wall-clock scheduler; you drive it with `advance()`.
