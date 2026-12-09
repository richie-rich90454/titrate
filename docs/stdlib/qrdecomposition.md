# QrDecomposition

Householder QR decomposition of an `m x n` matrix, producing `A = Q * R`. Matrices are `ArrayList<ArrayList<double>>` in row-major order; `Q` is `m x m` orthogonal and `R` is `m x n` upper triangular.

```titrate
import tt.linalg.QrDecomposition;
```

## API

| Signature | Description |
|---|---|
| `qrHouseholder(a: ArrayList<ArrayList<double>>): QrResult` | Compute the QR factorization with Householder reflections. |
| `QrResult.q: ArrayList<ArrayList<double>>` | Orthogonal `m x m` factor. |
| `QrResult.r: ArrayList<ArrayList<double>>` | Upper-triangular `m x n` factor. |
| `QrResult.init(q: ArrayList<ArrayList<double>>, r: ArrayList<ArrayList<double>>)` | Construct a result from `Q` and `R`. |

## Example

```titrate
let a: ArrayList<ArrayList<double>> = new ArrayList<ArrayList<double>>();

let r0: ArrayList<double> = new ArrayList<double>();
r0.add(1.0); r0.add(2.0);
let r1: ArrayList<double> = new ArrayList<double>();
r1.add(3.0); r1.add(4.0);
let r2: ArrayList<double> = new ArrayList<double>();
r2.add(5.0); r2.add(6.0);
a.add(r0); a.add(r1); a.add(r2);

let res: QrResult = qrHouseholder(a);

// Q is 3x3 and R is 3x2, so Q * R reconstructs A.
let q00: double = res.q.get(0).get(0);
let r00: double = res.r.get(0).get(0);
```

## Notes

- The number of columns is taken from the first row; every row must have the same length.
- `Q` is always square (`m x m`) while `R` keeps the input shape (`m x n`).
- An empty matrix, or a matrix whose first row has zero columns, returns `QrResult` with empty `q` and `r`.
- Cost is `O(m * n * min(m, n))` time and `O(m^2 + m * n)` space.
- Columns whose remaining vector has norm at most `1e-15` are skipped.
