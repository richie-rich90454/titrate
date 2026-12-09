# FsWatcher

In-memory model of a filesystem watch list and event log. `record()` only accepts events for watched paths; no filesystem access occurs.

```titrate
import tt::platform::FsWatcher;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `FsWatcher.init` | `init(root: string)` | Create a watcher rooted at `root` |
| `FsWatcher.watch` | `watch(path: string): bool` | Start watching; `false` if already watched |
| `FsWatcher.unwatch` | `unwatch(path: string): bool` | Stop watching; `false` if not watched |
| `FsWatcher.record` | `record(path: string, kind: string): bool` | Log an event for a watched path |
| `FsWatcher.eventCount` | `eventCount(): int` | Logged events |
| `FsWatcher.watchedCount` | `watchedCount(): int` | Watched paths |
| `FsWatcher.isWatched` | `isWatched(path: string): bool` | Whether a path is watched |
| `FsWatcher.drainEvents` | `drainEvents(): ArrayList<string>` | Return and clear the event log |
| `FsWatcher.clearEvents` | `clearEvents(): void` | Clear the event log |

Public field: `root: string`.

## Example

```titrate
let w: FsWatcher = new FsWatcher("/data");
w.watch("/data/a.txt");
w.record("/data/a.txt", "create");   // true
w.record("/data/b.txt", "create");   // false (not watched)

let events: ArrayList<string> = w.drainEvents(); // ["create:/data/a.txt"]
```

## Notes

- Events are stored as `"kind:path"`.
- `record` returns `false` (and logs nothing) for unwatched paths.
- This does not touch the real filesystem; it is a deterministic model for tests.
