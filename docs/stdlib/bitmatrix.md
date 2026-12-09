# BitMatrix

A fixed `rows x cols` boolean matrix with transpose support. Cells default to `false`; `set` and `clear` flip individual positions and `test` reads them.

```titrate
import tt::datastruct::BitMatrix;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(rows: int, cols: int)` | Allocate the matrix; negative dimensions are clamped to 0. |
| `set` | `set(row: int, col: int): void` | Set a cell to true. |
| `clear` | `clear(row: int, col: int): void` | Set a cell to false. |
| `test` | `test(row: int, col: int): bool` | Read a cell. |
| `rowCount` | `rowCount(): int` | Number of rows. |
| `colCount` | `colCount(): int` | Number of columns. |
| `transpose` | `transpose(): BitMatrix` | Return a new matrix with rows and columns swapped. |

## Example

```titrate
let m: BitMatrix = new BitMatrix(2, 3);
m.set(0, 1);
m.set(1, 2);

let t: BitMatrix = m.transpose();
io::println(Integer.toString(t.rowCount())); // 3
io::println(Boolean.toString(t.test(1, 0))); // true
io::println(Boolean.toString(t.test(1, 1))); // false
```

## Notes

- Out-of-range indices are ignored by `set`/`clear` and read as `false` by `test`.
- The backing storage is a list of per-row boolean lists, not packed bits.
- `transpose()` allocates a new matrix; the original is unchanged.
