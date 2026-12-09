# AudioDevice

A pure-Titrate wrapper around the host audio output primitive. It owns device
capability and playback intent; PCM generation lives in `tt::audio::Synth`.

```titrate
import tt::audio::AudioDevice;
```

## API

| Type | Member | Signature | Description |
|------|--------|-----------|-------------|
| `AudioDevice` | `init` | `init(rate: double, ch: int)` | Configure sample rate and channels |
| `AudioDevice` | `isAvailable` | `isAvailable(): bool` | Ask the host for output availability |
| `AudioDevice` | `play` | `play(buffer: ArrayList<double>): Result<bool, string>` | Deliver PCM to the host |
| top-level | `outputAvailable` | `outputAvailable(): bool` | Host availability query |

Public fields: `sampleRate`, `channels`. Constant:
`AUDIO_OUTPUT_UNAVAILABLE = "audio output unavailable"`.

## Example

```titrate
import tt::audio::AudioDevice;
import tt::util::ArrayList;

let device = new AudioDevice(44100.0, 2);
let pcm = new ArrayList<double>();
pcm.add(0.0);

if (AudioDevice.outputAvailable()) {
    let r = device.play(pcm);
    io::println(Boolean.toString(r.isOk()));
} else {
    io::println("no audio output");
}
```

## Notes

- Rust `std` has no audio output API on any platform, so with only the standard
  library the host reports unavailable and `play` returns
  `Err("audio output unavailable")`.
- `play` returns `Ok(true)` only when the host primitive returns an empty
  message; it never claims success without a real device.
- Availability is queried from the host rather than hard-coded.
