# Asyncore

A Python `asyncore` analog for cooperative socket-handler dispatch. `Dispatcher`
wraps a `Socket` and exposes readable/writable hooks; the `loop` function polls
every registered dispatcher and calls the handler hooks in turn.

```titrate
import tt::net::Asyncore;
```

## API

| Type | Member | Signature | Description |
|------|--------|-----------|-------------|
| `Dispatcher` | `init` | `init()` | Create and register a dispatcher |
| `Dispatcher` | `initWithSocket` | `initWithSocket(sock: Socket)` | Wrap a connected socket |
| `Dispatcher` | `createSocket` | `createSocket(family: int, sockType: int): void` | Allocate a socket |
| `Dispatcher` | `bind` | `bind(host: string, port: int): void` | Bind the socket |
| `Dispatcher` | `listen` | `listen(backlog: int): void` | Mark the socket listening |
| `Dispatcher` | `connect` | `connect(host: string, port: int): void` | Connect outbound |
| `Dispatcher` | `send` | `send(data: string): int` | Send data |
| `Dispatcher` | `recv` | `recv(bufferSize: int): string` | Receive data |
| `Dispatcher` | `accept` | `accept(): Socket` | Accept a connection |
| `Dispatcher` | `close` | `close(): void` | Close and unregister |
| `Dispatcher` | `readable` | `readable(): bool` | Readable hook |
| `Dispatcher` | `writable` | `writable(): bool` | Writable hook |
| `Dispatcher` | `handleRead` | `handleRead(): void` | Readable override |
| `Dispatcher` | `handleWrite` | `handleWrite(): void` | Writable override |
| `Dispatcher` | `handleAccept` | `handleAccept(): void` | Accept override |
| `Dispatcher` | `handleConnect` | `handleConnect(): void` | Connect-complete override |
| `Dispatcher` | `handleClose` | `handleClose(): void` | Peer-close override |
| `Dispatcher` | `handleError` | `handleError(): void` | Error override |
| top-level | `loop` | `loop(timeout: int, useCount: int): int` | Poll loop with timeout and cycle limit |
| top-level | `loop` | `loop(): int` | `loop(500, -1)` |
| top-level | `addChannel` | `addChannel(d: Dispatcher): int` | Register a dispatcher |
| top-level | `delChannel` | `delChannel(d: Dispatcher): void` | Unregister a dispatcher |
| top-level | `channelCount` | `channelCount(): int` | Registered count |
| top-level | `closeAll` | `closeAll(): void` | Close and reset every dispatcher |

Constants: `AF_INET`, `AF_INET6`, `SOCK_STREAM`, `SOCK_DGRAM`.

## Example

```titrate
import tt::net::Asyncore;

let server = new Dispatcher();
server.bind("127.0.0.1", 9000);
server.listen(16);
// Subclass Dispatcher to override handleAccept/handleRead.
let cycles = Asyncore.loop(100, 10);   // 10 polling cycles
Asyncore.closeAll();
```

## Notes

- `loop(timeout, useCount)` sleeps `timeout` milliseconds per cycle; a
  `useCount` of -1 runs until the registry is empty.
- Each dispatcher catches errors from its hooks and routes them to
  `handleError`, which logs and closes by default.
- `Dispatcher.init` registers the instance automatically; `close` unregisters
  it.
- The registry (`_channelMap`) and `_nextId` are public, so external code can
  inspect the active set.
