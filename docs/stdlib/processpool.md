# ProcessPool

Round-robin virtual workers over a FIFO job queue. `step()` assigns one job to the next worker; no real processes are created.

```titrate
import tt::platform::ProcessPool;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `ProcessPool.init` | `init(workers: int)` | Create a pool; `workers < 1` becomes 1 |
| `ProcessPool.submit` | `submit(job: string): void` | Queue a job |
| `ProcessPool.step` | `step(): string` | Assign the next job, returning `"w<worker>:<job>"` or `""` |
| `ProcessPool.runAll` | `runAll(): int` | Drain the queue; returns how many jobs ran |
| `ProcessPool.jobCount` | `jobCount(): int` | Queued jobs |
| `ProcessPool.workerTotal` | `workerTotal(): int` | Number of workers |
| `ProcessPool.load` | `load(worker: int): int` | Jobs assigned to a worker, or `-1` if out of range |
| `ProcessPool.idleWorkers` | `idleWorkers(): int` | Workers with zero assigned jobs |

## Example

```titrate
let pool: ProcessPool = new ProcessPool(2);
pool.submit("j1");
pool.submit("j2");
pool.submit("j3");

io::println(pool.step()); // "w0:j1"
io::println(pool.step()); // "w1:j2"
io::println(pool.step()); // "w0:j3"
io::println(pool.step()); // ""
```

## Notes

- This is an in-memory simulation; no OS processes or threads are spawned.
- Jobs are assigned round-robin across workers.
- `load` returns `-1` for an out-of-range worker index.
