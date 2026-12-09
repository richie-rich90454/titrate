# LuDecomposition

LU decomposition with partial pivoting for square matrices, satisfying `P * A = L * U`. Matrices are `ArrayList<ArrayList<double>>` in row-major order; `L` is unit lower triangular, `U` is upper triangular, and `P` is a permutation matrix.

```titrate
import tt.linalg.LuDecomposition;
```

## API

| Signature | Description |
|---|---|
| `luDecompose(a: ArrayList<ArrayList<double>>): LuResult` | Factor a square matrix into `P`, `L` and `U`. |
| `LuResult.l: ArrayList<ArrayList<double>>` | Unit lower-triangular factor. |
| `LuResult.u: ArrayList<ArrayList<double>>` | Upper-triangular factor. |
| `LuResult.p: ArrayList<ArrayList<double>>` | Row permutation matrix. |
| `LuResult.init(l: ArrayList<ArrayList<double>>, u: ArrayList<ArrayList<double>>, p: ArrayList<ArrayList<double>>)` | Construct a result from the three factors. |

## Example

```titrate
let a: ArrayList<ArrayList<double>> = new ArrayList<ArrayList<double>>();

let r0: ArrayList<double> = new ArrayList<double>();
r0.add(4.0); r0.add(3.0);
let r1: ArrayList<double> = new ArrayList<double>();
r1.add(6.0); r1.add(3.0);
a.add(r0); a.add(r1);

let res: LuResult = luDecompose(a);

// P * A == L * U
let lowerDiagonal: double = res.l.get(0).get(0); // 1.0
let upper: double = res.u.get(0).get(0);
```

## Notes

- The input is expected to be square and rectangular; shapes are not validated.
- Partial pivoting selects the largest-magnitude entry in each column.
- A pivot whose magnitude is at most `1e-15` leaves that column uneliminated, so singular matrices still return factors.
- Cost is `O(n^3)` time and `O(n^2)` space.
- An empty matrix returns `LuResult` with empty `l`, `u` and `p`.
