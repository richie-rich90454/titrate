# tensorext

The `tt.ml.TensorExt` module provides `TensorExt`, a dense tensor over a flat `ArrayList<double>` with explicit shape metadata, plus shape helpers and elementwise operations.

```titrate
import tt::ml::TensorExt;
```

## API

| Signature | Description |
|---|---|
| `fn init(shape: ArrayList<int>)` | Create a zero-filled tensor with the given shape. |
| `numel(): int` | Product of the shape dimensions. |
| `rank(): int` | Number of dimensions. |
| `strides(): ArrayList<int>` | Row-major strides for the shape. |
| `flatIndex(indices: ArrayList<int>): int` | Flat offset for multi-dimensional indices, or `-1` if out of bounds. |
| `get(indices: ArrayList<int>): double` | Element at `indices`, or `0.0` if out of bounds. |
| `set(indices: ArrayList<int>, value: double): void` | Write at `indices`; ignored if out of bounds. |
| `reshape(newShape: ArrayList<int>): TensorExt` | Same elements under `newShape` when element counts match, otherwise an unchanged copy. |
| `add(other: TensorExt): TensorExt` | Elementwise sum, truncated to the shortest operand. |
| `mul(other: TensorExt): TensorExt` | Elementwise product, truncated to the shortest operand. |
| `scale(s: double): TensorExt` | Every element multiplied by `s`. |
| `sum(): double` | Sum of all elements (`0.0` when empty). |
| `mean(): double` | Arithmetic mean (`0.0` when empty). |
| `tensorExtFromArray(values: ArrayList<double>, shape: ArrayList<int>): TensorExt` | Build a tensor from flat data, padding or truncating to `shape`. |

Fields `data` and `shape` are public.

## Example

```titrate
let shape: ArrayList<int> = new ArrayList<int>();
shape.add(2); shape.add(3);
let t: TensorExt = new TensorExt(shape);

let at: ArrayList<int> = new ArrayList<int>();
at.add(1); at.add(2);
t.set(at, 6.0);

io::println(Double.toString(t.get(at)));       // 6.0
io::println(Integer.toString(t.flatIndex(at))); // 5
io::println(Double.toString(t.sum()));         // 6.0
io::println(Double.toString(t.mean()));        // 1.0
let doubled: TensorExt = t.scale(2.0);
```

## Notes

- Indices are row-major; `get` silently returns `0.0` and `set` silently ignores out-of-range coordinates.
- `add` and `mul` align by flat position, not by shape, and stop at the shortest operand.
