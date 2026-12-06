# AsyncRuntime

A cooperative in-memory ready queue that models task submission, polling, and
draining without spawning OS threads. Its behaviour is deterministic on every
backend.

```titrate
import tt::platform::AsyncRuntime;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init(capacity: int)` | Create a runtime; negative capacity becomes 0 |
| `submit` | `submit(name: string): int` | Enqueue a task name and return its sequence number |
| `poll` | `poll(): string` | Dequeue and return the next task, or `""` |
| `runAll` | `runAll(): int` | Drain the queue; returns tasks run |
| `pending` | `pending(): int` | Queued task count |
| `completedCount` | `completedCount(): int` | Tasks polled so far |
| `clear` | `clear(): void` | Drop queued tasks and reset the counter |

The public field `capacity` holds the configured capacity.

## Example

```titrate
import tt::platform::AsyncRuntime;

let rt = new AsyncRuntime(4);
rt.submit("load");
rt.submit("compute");
io::println(Integer.toString(rt.pending()));        // 2
io::println(rt.poll());                             // load
io::println(Integer.toString(rt.completedCount())); // 1
let ran = rt.runAll();                              // 1
io::println(Integer.toString(ran));
```

## Notes

- `capacity` is recorded but not enforced: `submit` always accepts a task.
- `submit` returns `completed + pending` after enqueueing, i.e. the task's
  1-based sequence number.
- `poll` returns `""` when the queue is empty; `runAll` returns the number of
  tasks it drained.
- Tasks are plain strings; the runtime does not execute code, it only models
  scheduling order.
