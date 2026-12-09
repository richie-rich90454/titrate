# tabulardata

The `tt.datascience.TabularData` module provides `TabularData`, a named-column table of double rows with lookup helpers. Rows may be ragged.

```titrate
import tt::datascience::TabularData;
```

## API

| Signature | Description |
|---|---|
| `fn init(columnNames: ArrayList<string>)` | Create an empty table with the given column names. |
| `addRow(row: ArrayList<double>): void` | Append a row; it may be shorter or longer than the column count. |
| `rowCount(): int` | Number of rows. |
| `columnCount(): int` | Number of named columns. |
| `columnIndex(name: string): int` | Position of a column name, or `-1`. |
| `column(name: string): ArrayList<double>` | Extract one column, skipping rows shorter than its index. |
| `cell(row: int, column: string): double` | Bounds-safe cell value; `0.0` for any missing row, column, or field. |
| `columnMean(name: string): double` | Mean of an extracted column; `0.0` when empty. |

Fields `columnNames` and `rows` are public.

## Example

```titrate
let names: ArrayList<string> = new ArrayList<string>();
names.add("a"); names.add("b");
let t: TabularData = new TabularData(names);

let r1: ArrayList<double> = new ArrayList<double>();
r1.add(1.0); r1.add(2.0);
let r2: ArrayList<double> = new ArrayList<double>();
r2.add(3.0); r2.add(4.0);
t.addRow(r1);
t.addRow(r2);

io::println(Double.toString(t.columnMean("a")));  // 2.0
io::println(Double.toString(t.cell(1, "b")));     // 4.0
io::println(Double.toString(t.cell(99, "a")));    // 0.0
io::println(Integer.toString(t.columnIndex("b"))); // 1
```

## Notes

- Missing data is indistinguishable from a real `0.0` through `cell` and `columnMean`.
- `column` silently skips short rows, so its length can differ from `rowCount`.
