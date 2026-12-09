# Callback

A lightweight training hook that records epoch and batch counts plus first/last loss. It is a plain class, not an interface, so trainers can accept it without polymorphism.

```titrate
import tt::ml::Callback;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init()` | Reset counters and losses to zero. |
| `onEpochBegin` | `onEpochBegin(epoch: int): void` | Increment the epoch count. |
| `onBatchEnd` | `onBatchEnd(loss: double): void` | Increment the batch count and record loss. |
| `onEpochEnd` | `onEpochEnd(epoch: int, loss: double): void` | Record loss; capture first loss on the initial epoch. |

Public fields: `epochsSeen: int`, `batchesSeen: int`, `firstLoss: double`, `lastLoss: double`.

## Example

```titrate
let cb: Callback = new Callback();
cb.onEpochBegin(0);
cb.onBatchEnd(3.0);
cb.onBatchEnd(2.0);
cb.onEpochEnd(0, 2.0);

io::println(Integer.toString(cb.epochsSeen));  // 1
io::println(Integer.toString(cb.batchesSeen)); // 2
io::println(Double.toString(cb.firstLoss));    // 2.0
io::println(Double.toString(cb.lastLoss));     // 2.0
```

## Notes

- `firstLoss` is only captured when the first epoch ends and at least one batch has run.
- Calling `onEpochEnd` without `onEpochBegin` leaves `epochsSeen` at zero but still updates `lastLoss`.
- Counters only ever increase; there is no reset method.
