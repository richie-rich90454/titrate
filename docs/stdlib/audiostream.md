# AudioStream

A bounded FIFO of PCM samples written in pure Titrate. Writes beyond capacity
are dropped (and counted), and reads pull from the head.

```titrate
import tt::audio::AudioStream;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init(capacity: int)` | Create a stream; capacity below 1 becomes 1 |
| `write` | `write(buffer: ArrayList<double>): int` | Enqueue samples; returns accepted count |
| `read` | `read(frames: int): ArrayList<double>` | Dequeue up to `frames` samples |
| `available` | `available(): int` | Buffered sample count |
| `isFull` | `isFull(): bool` | Whether the buffer is at capacity |
| `clear` | `clear(): void` | Drop samples and reset the drop counter |

Public fields: `capacity`, `samples`, `dropped`.

## Example

```titrate
import tt::audio::AudioStream;
import tt::util::ArrayList;

let stream = new AudioStream(4);
let input = new ArrayList<double>();
input.add(0.25); input.add(0.5); input.add(0.75);

io::println(Integer.toString(stream.write(input)));  // 3
let head = stream.read(2);                            // [0.25, 0.5]
io::println(Integer.toString(stream.available()));    // 1
stream.clear();
```

## Notes

- `write` accepts samples until the buffer is full, then increments `dropped`
  for each rejected sample; it returns how many were accepted.
- `read` returns at most `frames` samples and fewer when the buffer is short;
  `frames <= 0` returns an empty list.
- `capacity` is at least 1 even if a smaller value is passed.
- `clear` resets both the buffer and the `dropped` counter.
