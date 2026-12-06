# AudioBuffer

Multi-channel audio sample buffer with basic editing and DSP helpers.

```titrate
import tt::audio::AudioBuffer;
```

## API

| Signature | Description |
|---|---|
| `AudioBuffer.init(rate: int, ch: int)` | Create a buffer with `ch` empty channels at `rate` Hz. |
| `numFrames(): int` | Frames per channel (taken from channel 0). |
| `duration(): double` | Length in seconds (`frames / sampleRate`). |
| `getSample(channel: int, frame: int): double` | Read a sample; out-of-range gives 0.0. |
| `setSample(channel: int, frame: int, value: double): void` | Write a sample; out-of-range is ignored. |
| `addFrame(values: ArrayList<double>): void` | Append one frame, one value per channel. |
| `normalize(): void` | Scale so the peak absolute sample is 1.0. |
| `fadeIn(durationSec: double): void` | Linear fade in at the start. |
| `fadeOut(durationSec: double): void` | Linear fade out at the end. |
| `mix(other: AudioBuffer): AudioBuffer` | New buffer averaging this and `other`. |
| `splice(startFrame: int, endFrame: int): AudioBuffer` | New buffer for the half-open frame range. |
| `reversed(): AudioBuffer` | New buffer with frames reversed. |

The fields `sampleRate`, `channels` and `samples` (`ArrayList<ArrayList<double>>`) are public.

## Example

```titrate
import tt::audio::AudioBuffer;
import tt::util::ArrayList;

let buf: AudioBuffer = new AudioBuffer(8000, 1);
let frame: ArrayList<double> = new ArrayList<double>();
frame.add(0.5);
buf.addFrame(frame);
io::println(Double.toString(buf.duration()));        // 0.000125
buf.normalize();
io::println(Double.toString(buf.getSample(0, 0)));   // 1
```

## Notes

- Frame count is taken from channel 0; channels are not rebalanced.
- `getSample` returns 0.0 and `setSample` does nothing for out-of-range channel or frame.
- `addFrame` writes `min(channels, values.size())` values.
- `mix` averages samples with `(a + b) * 0.5` and keeps this buffer's rate and channel count.
- `fadeIn`/`fadeOut` operate in place over about `durationSec * sampleRate` frames.
