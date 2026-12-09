# Actor

A small message-passing actor runtime: mailboxes, an actor registry, and a supervised handler.

```titrate
import tt::concurrent::Actor;
```

## API

| Signature | Description |
|---|---|
| `ActorMessage.init(messageType: string, payload: Variant, sender: string)` | A message with a type tag, payload and sender id. |
| `ActorRef.init(id: string)` | A mailbox handle for one actor. |
| `ActorRef.send(message: ActorMessage): void` | Enqueue a message. |
| `ActorRef.receive(): ActorMessage` | Dequeue one message, or `null` when empty. |
| `ActorRef.hasMessages(): bool` | True if the mailbox is non-empty. |
| `ActorRef.ask(system: ActorSystem, msg: ActorMessage, timeoutMs: long): ActorMessage` | Send and busy-wait for a reply, or `null` on timeout. |
| `ActorRef.mailboxSize(): int` | Number of queued messages. |
| `Actor.init(id: string, handler: fn(ActorMessage): void)` | Standalone actor with a handler. |
| `Actor.receive(message: ActorMessage): void` | Run the handler for a message. |
| `Actor.setHandler(handler: fn(ActorMessage): void): void` | Replace the handler. |
| `ActorSystem.init()` | Create an empty system. |
| `ActorSystem.register(id: string, handler: fn(ActorMessage): void): ActorRef` | Register an actor and return its reference. |
| `ActorSystem.send(targetId: string, msg: ActorMessage): void` | Deliver to a registered actor. |
| `ActorSystem.start(): void` | Process messages until `stop()` is called (blocking loop). |
| `ActorSystem.stop(): void` | Ask `start()` to return. |
| `ActorSystem.processAll(): void` | Drain every actor's mailbox once. |
| `ActorSystem.processOne(id: string): bool` | Handle one message for an actor; false if none. |
| `ActorSystem.getActor(id: string): ActorRef` | Look up an actor reference. |
| `ActorSystem.actorCount(): int` | Number of registered actors. |
| `ActorSystem.removeActor(id: string): bool` | Unregister; false if absent. |
| `SupervisorStrategy.init(maxRetries: int, backoffMs: long, strategy: string)` | Retry policy (`"restart"`, `"stop"`, `"escalate"`). |
| `supervisedActor(system: ActorSystem, id: string, handler: fn(ActorMessage): void, strategy: SupervisorStrategy): ActorRef` | Register a handler wrapped with the retry policy. |

## Example

```titrate
import tt::concurrent::Actor;

let system: ActorSystem = new ActorSystem();
let ref: ActorRef = system.register("echo", fn(msg: ActorMessage): void {
    io::println(msg.messageType);
});
ref.send(new ActorMessage("hello", null, "main"));
system.processOne("echo");                          // prints: hello
io::println(Integer.toString(system.actorCount())); // 1
```

## Notes

- `start()` runs a blocking loop; call `stop()` from a handler or another thread.
- `ask()` polls with `Thread_sleep(1)` until the timeout and creates a reply actor per call.
- Delivery is by id and silently drops messages for unknown actors.
- Mailboxes are plain `ArrayList`s; there is no lock around them.
