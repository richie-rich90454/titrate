# Task

Cooperative async task wrapper around `Future<T>` plus a shared completion channel. The VM runs callables on the calling thread, so a task is already complete when `run()` returns; the `Future`/channel shape is kept for forward compatibility.

```titrate
import tt::async::Task;
import tt::concurrent::Future;
```

## API

| Member | Signature | Description |
|--------|-----------|-------------|
| `Task.init` | `init(id: long, name: string)` | Create an uncompleted task |
| `Task.future` | `future(): Future<T>` | Underlying future |
| `Task.get` | `get(): T` | Result value (blocks until done) |
| `Task.isDone` | `isDone(): bool` | Whether the future completed |
| `Task.isCancelled` | `isCancelled(): bool` | Whether it was cancelled |
| `Task.cancel` | `cancel(): bool` | Cancel the task |
| `Task.waitFor` | `waitFor(timeoutMs: int): bool` | Wait up to a timeout |
| `Task.hasError` | `hasError(): bool` | Whether it failed |
| `Task.error` | `error(): string` | Error message |
| `run` | `run<T>(name: string, callable: fn(): T): Task<T>` | Run a callable and return its task |
| `waitAll` | `waitAll<T>(tasks: ArrayList<Task<T>>, timeoutMs: int): bool` | Wait for every task or a timeout |
| `gather` | `gather<T>(tasks: ArrayList<Task<T>>): ArrayList<T>` | Results in task order |
| `nextCompletion` | `nextCompletion(timeoutMs: int): Variant` | Next completion event, `null` on timeout |
| `completions` | `completions(): ArrayList<Variant>` | Drain recorded completion events |

Public fields: `id: long`, `name: string`.

## Example

```titrate
let t: Task<int> = run<int>("double", fn(): int { return 21 * 2; });
io::println(Integer.toString(t.get())); // 42

let tasks: ArrayList<Task<int>> = new ArrayList<Task<int>>();
tasks.add(run<int>("one", fn(): int { return 1; }));
tasks.add(run<int>("two", fn(): int { return 2; }));
let values: ArrayList<int> = gather<int>(tasks); // [1, 2]
```

## Notes

- `run` executes the callable synchronously; a throwing callable resolves the future exceptionally (`hasError()`/`error()`).
- Completion events carry the task name.
- `nextCompletion` returns `null` when the timeout elapses.
