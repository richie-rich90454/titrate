# texttable

The `tt.lang.TextTable` module renders lists of rows as a bordered ASCII table.

```titrate
import tt::lang::TextTable;
```

## API

| Signature | Description |
|---|---|
| `renderTable(headers: ArrayList<string>, rows: ArrayList<ArrayList<string>>): string` | Render a full bordered table; returns `""` when there are no header columns. |

## Example

```titrate
let headers: ArrayList<string> = new ArrayList<string>();
headers.add("A");
headers.add("B");

let row1: ArrayList<string> = new ArrayList<string>();
row1.add("x");
row1.add("yy");
let row2: ArrayList<string> = new ArrayList<string>();
row2.add("zzz");
row2.add("w");

let rows: ArrayList<ArrayList<string>> = new ArrayList<ArrayList<string>>();
rows.add(row1);
rows.add(row2);

io::println(renderTable(headers, rows));
// +-----+----+
// | A   | B  |
// +-----+----+
// | x   | yy |
// +-----+----+
// | zzz | w  |
// +-----+----+
```

## Notes

- Column widths are the maximum cell length per column across headers and rows.
- Rows shorter than the header count are padded with empty cells; extra cells beyond the header count are ignored.
- Width is measured with `String.length`, so wide or combining characters may misalign.
