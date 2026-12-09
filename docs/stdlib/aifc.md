# Aifc

Reader and writer for AIFF and AIFC audio files, mirroring Python's `aifc`
module. Parsed data is held in `AifcAudio` (COMM fields plus raw SSND bytes),
and can be decoded to or encoded from an `AudioBuffer`.

```titrate
import tt::audio::Aifc;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `read` | `read(path: string): AifcAudio` | Parse an AIFF/AIFC file |
| `readAudioBuffer` | `readAudioBuffer(path: string): AudioBuffer` | Decode frames to doubles in `[-1, 1)` |
| `write` | `write(path: string, aifc: AifcAudio): void` | Serialize an `AifcAudio` |
| `writeAudioBuffer` | `writeAudioBuffer(path: string, buf: AudioBuffer): void` | Encode a buffer as 16-bit big-endian AIFF |
| `open` | `open(path: string, mode: string): AifcAudio` | Python-style `open`; `"r"`/`"rb"` read |

`AifcAudio` exposes public fields `formType`, `channels`, `numFrames`,
`sampleSize`, `sampleRate`, `compType`, `compName`, `samples`, `ssndOffset`,
`ssndBlockSize`, and methods:

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init()` | Default AIFF, mono, 44100 Hz, 16-bit |
| `sampwidth` | `sampwidth(): int` | Sample width in bytes (`sampleSize / 8`) |
| `isAifc` | `isAifc(): bool` | True when `formType` is `"AIFC"` |

Compression constants: `AIFF_FORM_AIFF`, `AIFF_FORM_AIFC`, `AIFC_COMP_NONE`,
`AIFC_COMP_TWOS`, `AIFC_COMP_SOWT`, `AIFC_COMP_RAW`, `AIFC_COMP_FL32`,
`AIFC_COMP_FL64`, `AIFC_COMP_ULAW`, `AIFC_COMP_ALAW`.

## Example

```titrate
import tt::audio::Aifc;
import tt::audio::AudioBuffer;

let buf = new AudioBuffer(44100, 1);
buf.addFrame(...);                       // fill with samples in [-1, 1)
Aifc.writeAudioBuffer("out.aiff", buf);

let parsed = Aifc.read("out.aiff");
io::println(Integer.toString(parsed.channels));
io::println(Double.toString(parsed.sampleRate));

let decoded = Aifc.readAudioBuffer("out.aiff");
```

## Notes

- Supported AIFC compression types: `NONE`, `twos`, `sowt`, `raw `, `fl32`,
  `ulaw`, and `alaw` decoding; `fl64` is declared but decoded as 0.
- `open` only reads for `"r"`/`"rb"`; any other mode returns an empty
  `AifcAudio` rather than opening a write handle.
- `writeAudioBuffer` always writes uncompressed 16-bit big-endian AIFF.
- Files are stored as hex text because `File_readBytes` is not reliably typed
  across backends; `read` converts the hex back to bytes.
- A zero or bogus FORM size is ignored so trailing chunks are still parsed.
