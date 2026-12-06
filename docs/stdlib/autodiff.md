# Autodiff

Automatic differentiation utilities: forward-mode via `DualNumber` and
finite-difference gradient, Jacobian, and Hessian helpers for vector-valued
functions.

```titrate
import tt::math::Autodiff;
```

## API

| Type | Member | Signature | Description |
|------|--------|-----------|-------------|
| `DualNumber` | `init` | `init(val: double, deriv: double)` | Value plus derivative seed |
| `DualNumber` | `add`/`sub` | `add(other: DualNumber): DualNumber`, `sub(other: DualNumber): DualNumber` | Arithmetic |
| `DualNumber` | `mul`/`div` | `mul(other: DualNumber): DualNumber`, `div(other: DualNumber): DualNumber` | Arithmetic |
| `DualNumber` | `neg` | `neg(): DualNumber` | Negation |
| `DualNumber` | `pow` | `pow(n: double): DualNumber` | Power with constant exponent |
| `DualNumber` | `toString` | `toString(): string` | Debug representation |
| top-level | `dualSin` | `dualSin(x: DualNumber): DualNumber` | sin |
| top-level | `dualCos` | `dualCos(x: DualNumber): DualNumber` | cos |
| top-level | `dualTan` | `dualTan(x: DualNumber): DualNumber` | tan |
| top-level | `dualExp` | `dualExp(x: DualNumber): DualNumber` | exp |
| top-level | `dualLn` | `dualLn(x: DualNumber): DualNumber` | ln |
| top-level | `dualSqrt` | `dualSqrt(x: DualNumber): DualNumber` | sqrt |
| top-level | `dualAbs` | `dualAbs(x: DualNumber): DualNumber` | abs |
| top-level | `dualPow` | `dualPow(base: DualNumber, exp: DualNumber): DualNumber` | `base^exp` |
| top-level | `gradient` | `gradient(f: fn(ArrayList<double>): double, point: ArrayList<double>): ArrayList<double>` | Central-difference gradient |
| top-level | `jacobian` | `jacobian(f: fn(ArrayList<double>): ArrayList<double>, point: ArrayList<double>): ArrayList<ArrayList<double>>` | Central-difference Jacobian |
| top-level | `hessian` | `hessian(f: fn(ArrayList<double>): double, point: ArrayList<double>): ArrayList<ArrayList<double>>` | Central-difference Hessian |
| top-level | `hessianDual` | `hessianDual(f: fn(ArrayList<DualNumber>): DualNumber, x: ArrayList<double>): ArrayList<ArrayList<double>>` | Hessian using dual seeds |

## Example

```titrate
import tt::math::Autodiff;
import tt::util::ArrayList;

let x = new DualNumber(2.0, 1.0);
let y = dualSin(x);                  // val = sin(2), deriv = cos(2)

let point = new ArrayList<double>();
point.add(1.0);
point.add(2.0);
let g = gradient(fn(p: ArrayList<double>): double {
    return p.get(0) * p.get(0) + p.get(1);
}, point);                          // [2, 1]
```

## Notes

- `DualNumber.pow(n)` treats `n` as a constant; use `dualPow` when the exponent
  is itself a variable.
- Finite-difference helpers use a fixed central-difference step of `1e-8`, so
  results are approximate and sensitive to function scaling.
- `hessian`/`hessianDual` return a symmetric matrix: the lower triangle is
  computed and the upper triangle is mirrored.
- `gradient`, `jacobian`, and `hessian` temporarily mutate `point` and restore
  it before returning.
