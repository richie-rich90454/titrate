# synthwave

The `tt.audio.SynthWave` module provides `SynthWave`, deterministic wavetable synthesis over a cached table of doubles.

```titrate
import tt::audio::SynthWave;
```

## API

| Signature | Description |
|---|---|
| `fn init(sampleRate: int)` | Create a synthesizer; a non-positive rate is stored as 0. |
| `tableSize(): int` | Number of entries in the wavetable. |
| `buildSineTable(size: int): void` | Replace the table with `size` sine samples. |
| `buildSawTable(size: int): void` | Replace the table with a sawtooth ramp from -1 to 1. |
| `buildSquareTable(size: int, duty: double): void` | Replace the table with a square wave of the given duty cycle. |
| `sampleAt(phase: double): double` | Linearly interpolated table value at a wrapped phase. |
| `render(freq: double, frames: int): ArrayList<double>` | Render `frames` samples of a `freq`-Hz tone. |

Fields `sampleRate` and `wavetable` are public.

## Example

```titrate
let wave: SynthWave = new SynthWave(4);
wave.buildSineTable(4);

io::println(Double.toString(wave.sampleAt(0.25)));  // 1.0
io::println(Double.toString(wave.sampleAt(0.5)));   // 0.0

let out: ArrayList<double> = wave.render(1.0, 4);   // one full cycle
wave.buildSquareTable(4, 0.5);
io::println(Double.toString(wave.sampleAt(0.1)));   // 1.0
io::println(Double.toString(wave.sampleAt(0.6)));   // -1.0
```

## Notes

- `sampleAt` returns `0.0` for an empty table and the single entry for a one-entry table.
- `render` emits zeros when `sampleRate <= 0`.
- No anti-aliasing is applied; high frequencies alias at low sample rates.
