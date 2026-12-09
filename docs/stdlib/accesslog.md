# AccessLog

`AccessLog` is an append-only audit trail of access decisions. Each entry is a
`(subject, action, resource, decision)` tuple; the log supports appending,
counting, filtering, and snapshotting, but never removal or clearing.

```titrate
import tt::security::AccessLog;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init()` | Create an empty log |
| `record` | `record(subject: string, action: string, resource: string, decision: string): void` | Append one decision entry |
| `size` | `size(): int` | Number of entries |
| `isEmpty` | `isEmpty(): bool` | True when no entries exist |
| `snapshot` | `snapshot(): ArrayList<(string, string, string, string)>` | Copy of all entries |
| `filterBySubject` | `filterBySubject(subject: string): ArrayList<(string, string, string, string)>` | Entries for one subject |
| `countByDecision` | `countByDecision(decision: string): int` | Count entries with an exact decision string |
| `summary` | `summary(): string` | `total=<n> allow=<n> deny=<n>` |

## Example

```titrate
import tt::security::AccessLog;

let log = new AccessLog();
log.record("alice", "read", "doc:1", "allow");
log.record("bob", "write", "doc:2", "deny");
log.record("alice", "write", "doc:1", "allow");

io::println(log.summary());                 // total=3 allow=2 deny=1
io::println(Integer.toString(log.size()));  // 3

let alice = log.filterBySubject("alice");   // 2 entries
let denies = log.countByDecision("deny");   // 1
```

## Notes

- The log is append-only: there is no `remove` or `clear`.
- `summary()` counts decisions whose string is exactly `"allow"` or `"deny"`;
  other decision labels are included in `total` but not in either counter.
- `snapshot()` and `filterBySubject()` return new lists, so mutating them does
  not affect the log.
