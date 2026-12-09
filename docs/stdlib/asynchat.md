# Asynchat

A Python `asynchat` analog built on `Asyncore`. `AsyncChat` is a `Dispatcher`
that accumulates input until a terminator, then calls `foundTerminator`, while
outbound data is queued in a `Fifo` of strings and producers.

```titrate
import tt::net::Asynchat;
```

## API

| Type | Member | Signature | Description |
|------|--------|-----------|-------------|
| `Fifo` | `init` | `init()` | Empty outbound queue |
| `Fifo` | `push` | `push(item: Variant): void` | Queue a string or producer |
| `Fifo` | `pop` | `pop(): string` | Next chunk, or `""` when drained |
| `Fifo` | `isEmpty` | `isEmpty(): bool` | Nothing left to send |
| `Fifo` | `size` | `size(): int` | Queued item count |
| `Producer` | `more` | `more(): string` | Yield the next chunk |
| `Producer` | `isFinished` | `isFinished(): bool` | Whether exhausted |
| `SimpleProducer` | `init` | `init(data: string)` | Producer of one string |
| `SimpleProducer` | `more` | `more(): string` | Return the string once |
| `SimpleProducer` | `isFinished` | `isFinished(): bool` | Whether yielded |
| `AsyncChat` | `init` | `init()` | Create a dispatcher |
| `AsyncChat` | `setTerminator` | `setTerminator(term: Variant): void` | String, byte count, or `null` |
| `AsyncChat` | `getTerminator` | `getTerminator(): Variant` | Current terminator |
| `AsyncChat` | `push` | `push(data: string): void` | Queue outbound data |
| `AsyncChat` | `pushWithProducer` | `pushWithProducer(producer: Producer): void` | Queue a producer |
| `AsyncChat` | `closeWhenDone` | `closeWhenDone(): void` | Close after the queue drains |
| `AsyncChat` | `collectIncomingData` | `collectIncomingData(data: string): void` | Override to absorb data |
| `AsyncChat` | `foundTerminator` | `foundTerminator(): void` | Override for framing |
| `AsyncChat` | `handleRead` | `handleRead(): void` | Drive the input state machine |
| `AsyncChat` | `handleWrite` | `handleWrite(): void` | Drain the outbound queue |
| `AsyncChat` | `writable` | `writable(): bool` | Whether outbound data is pending |
| top-level | `wrapSocket` | `wrapSocket(sock: Socket): AsyncChat` | Chat over a connected socket |
| top-level | `simpleProducer` | `simpleProducer(data: string): SimpleProducer` | Build a producer |
| top-level | `fifo` | `fifo(): Fifo` | Build an empty FIFO |

## Example

```titrate
import tt::net::Asynchat;

let chat = new AsyncChat();
chat.setTerminator("\n");
chat.push("hello\n");
// Subclass or assign handlers for collectIncomingData / foundTerminator,
// then register the dispatcher with an Asyncore loop.
```

## Notes

- `setTerminator` accepts a `string` (frame ends when it is seen), an `int`
  (frame ends after that many bytes), or `null` (raw mode; no framing).
- `collectIncomingData` and `foundTerminator` are no-ops in the base class and
  are meant to be overridden.
- `handleRead`/`handleWrite`/`writable` rely on socket and lifecycle members
  inherited from `Dispatcher` (see the Asyncore documentation).
- `Fifo.pop` drops exhausted producers as it drains; `isEmpty` discards items
  that can no longer yield data.
