# JacobiEigen

Jacobi eigenvalue iteration for real symmetric matrices. Matrices are square `ArrayList<ArrayList<double>>` in row-major order, and the result carries both eigenvalues and eigenvectors.

```titrate
import tt.linalg.JacobiEigen;
```

## API

| Signature | Description |
|---|---|
| `jacobiEigen(a: ArrayList<ArrayList<double>>): JacobiResult` | Diagonalize a symmetric matrix by repeated Jacobi rotations. |
| `JacobiResult.values: ArrayList<double>` | Eigenvalues, one per matrix dimension. |
| `JacobiResult.vectors: ArrayList<ArrayList<double>>` | Row-major eigenvector matrix. |
| `JacobiResult.init(values: ArrayList<double>, vectors: ArrayList<ArrayList<double>>)` | Construct a result from values and vectors. |

## Example

```titrate
let a: ArrayList<ArrayList<double>> = new ArrayList<ArrayList<double>>();

let r0: ArrayList<double> = new ArrayList<double>();
r0.add(2.0); r0.add(1.0);
let r1: ArrayList<double> = new ArrayList<double>();
r1.add(1.0); r1.add(2.0);
a.add(r0); a.add(r1);

let res: JacobiResult = jacobiEigen(a);

// values are 1.0 and 3.0 (in some order)
let first: double = res.values.get(0);
// column j of res.vectors is the eigenvector for res.values.get(j)
let v0: double = res.vectors.get(0).get(0);
let v1: double = res.vectors.get(1).get(0);
```

## Notes

- The input must be real and symmetric; other matrices give meaningless results.
- Eigenvalues are not sorted.
- `vectors.get(i).get(j)` is row `i` of `V`; column `j` is the eigenvector for `values[j]`.
- Off-diagonal magnitudes below `1e-12` stop the iteration, capped at `100 * n * n` rotations.
- Cost is `O(n^3)` per sweep with `O(n^2)` space; convergence is quadratic on symmetric matrices.
- An empty matrix returns empty `values` and `vectors`.
