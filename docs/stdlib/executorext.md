# ExecutorExt

Deterministic FIFO executor: queues closures and runs them in submission order.

```titrate
import tt::async::ExecutorExt;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `ExecutorExt.init` | `init()` | Create an empty executor |
| `ExecutorExt.submit` | `submit(task: fn(): void): bool` | Queue a closure; `false` after shutdown |
| `ExecutorExt.submitAll` | `submitAll(tasks: ArrayList<fn(): void>): int` | Queue many; returns how many were accepted |
| `ExecutorExt.execute` | `execute(): int` | Drain and run the queue; returns how many ran |
| `ExecutorExt.runNext` | `runNext(): bool` | Run one queued closure; `false` if empty |
| `ExecutorExt.pending` | `pending(): int` | Queued closures |
| `ExecutorExt.getExecutedCount` | `getExecutedCount(): int` | Total closures run so far |
| `ExecutorExt.shutdown` | `shutdown(): void` | Reject further submissions |
| `ExecutorExt.isShutdown` | `isShutdown(): bool` | Whether shutdown was called |

## Example

```titrate
var trace: string = "";
let ex: ExecutorExt = new ExecutorExt();
ex.submit(fn(): void { trace = trace + "a"; });
ex.submit(fn(): void { trace = trace + "b"; });
let ran: int = ex.execute();          // 2
ex.shutdown();
let accepted: bool = ex.submit(fn(): void {}); // false
io::println(trace);                  // "ab"
```

## Notes

- Everything runs synchronously on the calling thread; there are no worker threads.
- `execute` drains the whole queue, `runNext` runs a single closure.
- After `shutdown`, `submit` returns `false` and nothing new is queued.
