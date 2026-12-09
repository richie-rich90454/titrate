# fftext

The `tt.datascience.FFTExt` module provides `FFTExt`, which computes the discrete Fourier transform of a real-valued signal and returns magnitudes. Power-of-two lengths use an iterative radix-2 Cooley-Tukey FFT; other lengths fall back to a direct DFT.

```titrate
import tt::datascience::FFTExt;
```

## API

| Signature | Description |
|---|---|
| `isPowerOfTwo(n: int): bool` | True when `n > 0` and `n` is a power of two. |
| `dft(values: ArrayList<double>): ArrayList<double>` | Direct O(n^2) DFT magnitudes. |
| `fft(values: ArrayList<double>): ArrayList<double>` | O(n log n) FFT magnitudes for power-of-two lengths, DFT otherwise. |

## Example

```titrate
let f: FFTExt = new FFTExt();

let impulse: ArrayList<double> = new ArrayList<double>();
impulse.add(1.0); impulse.add(0.0); impulse.add(0.0); impulse.add(0.0);
let flat: ArrayList<double> = f.fft(impulse);  // all magnitudes 1.0

let constant: ArrayList<double> = new ArrayList<double>();
constant.add(1.0); constant.add(1.0); constant.add(1.0); constant.add(1.0);
let bins: ArrayList<double> = f.fft(constant); // [4.0, 0.0, 0.0, 0.0]

io::println(Boolean.toString(f.isPowerOfTwo(8)));  // true
io::println(Boolean.toString(f.isPowerOfTwo(6)));  // false
```

## Notes

- Both methods return magnitudes `sqrt(re^2 + im^2)`, not complex coefficients, so phase information is lost.
- `fft` silently falls back to the O(n^2) DFT when the length is not a power of two.
- An empty input returns an empty list.
