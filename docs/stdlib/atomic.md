# Atomic

Atomic integer, long, and reference wrappers backed by native atomic handles.
Each class exposes read-modify-write operations with defined return values.

```titrate
import tt::concurrent::Atomic;
```

## API

| Type | Member | Signature | Description |
|------|--------|-----------|-------------|
| `AtomicInt` | `init` | `init(value: int)` | Create with an initial value |
| `AtomicInt` | `get` | `get(): int` | Current value |
| `AtomicInt` | `set` | `set(value: int): void` | Store a value |
| `AtomicInt` | `fetchAdd` | `fetchAdd(delta: int): int` | Add, returning the prior value |
| `AtomicInt` | `fetchSub` | `fetchSub(delta: int): int` | Subtract, returning the prior value |
| `AtomicInt` | `fetchOr` | `fetchOr(value: int): int` | Bitwise OR, prior value |
| `AtomicInt` | `fetchAnd` | `fetchAnd(value: int): int` | Bitwise AND, prior value |
| `AtomicInt` | `fetchXor` | `fetchXor(value: int): int` | Bitwise XOR, prior value |
| `AtomicInt` | `exchange` | `exchange(newValue: int): int` | Swap, returning the prior value |
| `AtomicInt` | `compareAndSwap` | `compareAndSwap(expected: int, newValue: int): bool` | Swap if equal |
| `AtomicInt` | `incrementAndGet` | `incrementAndGet(): int` | Add one, return the new value |
| `AtomicInt` | `decrementAndGet` | `decrementAndGet(): int` | Subtract one, return the new value |
| `AtomicLong` | `init` | `init(value: long)` | Create with an initial value |
| `AtomicLong` | `get`/`set` | `get(): long`, `set(value: long): void` | Read/write |
| `AtomicLong` | `fetchAdd`/`fetchSub` | `fetchAdd(delta: long): long`, `fetchSub(delta: long): long` | Arithmetic, prior value |
| `AtomicLong` | `compareAndSwap` | `compareAndSwap(expected: long, newValue: long): bool` | Swap if equal |
| `AtomicLong` | `incrementAndGet`/`decrementAndGet` | `incrementAndGet(): long`, `decrementAndGet(): long` | Adjust by one |
| `AtomicReference<T>` | `init` | `init(value: T)` | Create with an initial reference |
| `AtomicReference<T>` | `get`/`set` | `get(): T`, `set(value: T): void` | Read/write |
| `AtomicReference<T>` | `compareAndSwap` | `compareAndSwap(expected: T, newValue: T): bool` | Swap if equal |

## Example

```titrate
import tt::concurrent::Atomic;

let counter = new AtomicInt(0);
io::println(Integer.toString(counter.incrementAndGet())); // 1
io::println(Integer.toString(counter.fetchAdd(5)));       // 1 (prior value)
io::println(Integer.toString(counter.get()));              // 6

let exchanged = counter.exchange(10);
let swapped = counter.compareAndSwap(10, 20);

let ref = new AtomicReference<string>("a");
ref.set("b");
io::println(ref.get());                                   // b
```

## Notes

- `fetch*` and `exchange` return the value from before the operation;
  `incrementAndGet`/`decrementAndGet` return the value after it.
- `compareAndSwap` returns true only when the current value equals `expected`.
- `AtomicBool` lives in its own module and is documented separately.
- The wrappers hold an integer handle to native state, so copies share the same
  underlying atomic rather than duplicating it.
