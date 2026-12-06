# Barrier

Reusable cyclic barrier for synchronizing a fixed number of threads.

```titrate
import tt::concurrent::Barrier;
```

## API

| Signature | Description |
|---|---|
| `Barrier.init(parties: int)` | Create a barrier for `parties` participants. |
| `wait(): void` | Block until all parties have arrived, then release them together. |
| `arrive(): void` | Count one arrival without blocking. |
| `arriveAndDrop(): void` | Reduce the party count by one and count an arrival. |

## Example

```titrate
import tt::concurrent::Barrier;

let b: Barrier = new Barrier(1);
b.wait();          // returns immediately: parties == 1
b.arriveAndDrop();
// With parties > 1, each thread calls wait() and all continue together.
```

## Notes

- `wait()` blocks until `parties` threads have arrived, then starts a new generation.
- `arrive()` counts an arrival without waiting.
- `arriveAndDrop()` permanently reduces `parties` by one, for a thread that is leaving.
- Built on `Mutex`, `ConditionVariable` and `AtomicInt`; `parties` should be greater than 0.
