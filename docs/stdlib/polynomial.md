# polynomial

The `tt.datascience.Polynomial` module provides `Polynomial`, a dense real-coefficient polynomial stored low degree first: `coefficients[i]` is the coefficient of `x^i`.

```titrate
import tt::datascience::Polynomial;
```

## API

| Signature | Description |
|---|---|
| `fn init(coefficients: ArrayList<double>)` | Wrap coefficients in ascending degree order. |
| `degree(): int` | Highest non-zero degree, or `-1` for the zero polynomial. |
| `add(other: Polynomial): Polynomial` | Coefficient-wise sum. |
| `multiply(other: Polynomial): Polynomial` | Convolution product. |
| `evaluate(x: double): double` | Horner evaluation at `x`. |
| `derivative(): Polynomial` | Formal derivative. |

Field `coefficients` is public.

## Example

```titrate
// 2 + 3x + 4x^2
let coeffs: ArrayList<double> = new ArrayList<double>();
coeffs.add(2.0); coeffs.add(3.0); coeffs.add(4.0);
let p: Polynomial = new Polynomial(coeffs);

io::println(Integer.toString(p.degree()));      // 2
io::println(Double.toString(p.evaluate(2.0)));   // 24.0

let sum: Polynomial = p.add(p);                  // 4 + 6x + 8x^2
let product: Polynomial = p.multiply(p);
let d: Polynomial = p.derivative();              // 3 + 8x
io::println(Integer.toString(d.degree()));       // 1
```

## Notes

- Coefficients are ordered lowest degree first, the opposite of `tt.math.polynomial.Polynomial`, which stores them highest first and offers a much larger API.
- `degree` ignores trailing zero coefficients, so a constant polynomial has degree 0 and the zero polynomial has degree -1.
- There is no division, root finding, or fitting in this implementation.
