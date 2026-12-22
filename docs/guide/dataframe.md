# DataFrames

The dataframe layer in `lib/tt/dataframe/` gives you a column-oriented table
for data work without pulling in an external dependency. It has two types:

- `Series` (`Series.tr`) — a named column of `Variant` cells. A missing cell is
  `null`. The element kind (`int`, `double`, `string`, `bool`, `mixed`,
  `empty`) is a hint, not a constraint, so mixed columns are allowed.
- `DataFrame` (`DataFrame.tr`) — an ordered collection of named `Series`
  columns. Rows are the aligned index across columns.

```titrate
import tt::dataframe::Series;
import tt::dataframe::DataFrame;
```

## Series

A `Series` is created empty and filled with `add`, or built from an existing
cell list with the `series(name, values)` factory:

```titrate
let s: Series = new Series("price");
s.add(1.5);
s.add(null);        // missing
s.add(2);
let dtype: string = s.dtype();   // "double"
```

### Shape and access

| Method | Meaning |
|---|---|
| `size()` | Number of cells |
| `isEmpty()` | Whether there are no cells |
| `get(i)` | Cell at `i` (throws `IndexError` out of range) |
| `set(i, v)` | Replace a cell (throws out of range) |
| `add(v)` | Append a cell |
| `valuesRef()` | The backing `ArrayList<Variant>` — live, not a copy |

### Missing values

`null` marks a missing cell.

| Method | Meaning |
|---|---|
| `isMissingAt(i)` | Whether cell `i` is `null` |
| `missingCount()` | Number of `null` cells |
| `count()` | Number of non-missing cells |
| `fillMissing(v)` | New Series with `null`s replaced by `v` |
| `dropMissing()` | New Series with `null`s removed |

### Kind

`inferKind()` scans the non-missing cells and returns `int`, `double`,
`string`, `bool`, `mixed`, or `empty`. `dtype()` returns the cached `kind` when
it is known, otherwise `inferKind()`. `set` and `add` invalidate the cached
kind.

### Transforms (all return a new Series)

`copy`, `map(f)`, `filter(f)`, `mask(flags)`, `slice(start, stop)`, `head(n)`,
`tail(n)`, `sort()`, `sortDescending()`, `unique()`, and the arithmetic helpers
`plus`, `minus`, `times`, `divide`. Arithmetic takes either a `Series` of the
same length or a scalar `Variant`; a length mismatch throws `LengthError`.
`mask` requires a mask of the same length. Sorting is a stable insertion sort
with nulls last in both directions. `unique` and `valueCounts` preserve
first-seen order.

### Reductions

`sum`, `mean`, `std` (population standard deviation), `min`, `max` operate over
the numeric cells and skip non-numeric ones. `describe()` returns a
`HashMap<string, Variant>` with `name`, `kind`, `count`, `missing`, `sum`,
`mean`, `std`, `min`, and `max`.

## DataFrame

```titrate
let df: DataFrame = new DataFrame();
df.addColumn(s);                       // stores the Series by reference
let rows: int = df.rowCount();          // max column length
let cols: int = df.columnCount();
```

Column names are unique: `addColumn` replaces an existing column of the same
name rather than duplicating it. A column may be shorter than `rowCount()`;
missing cells read back as `null`.

### Access

| Method | Meaning |
|---|---|
| `column(name)` | Live `Series`, or `null` if absent |
| `columnAt(i)` | Live `Series` at index `i` (throws out of range) |
| `names()` | Live `ArrayList<string>` of column names |
| `columnIndex(name)` | Index or `-1` |
| `hasColumn(name)` | Whether the name exists |
| `addColumn(s)` | Store by reference, replacing a same-named column |
| `removeColumn(name)` | Remove and return the `Series`, or `null` |
| `row(i)` | `HashMap<string, Variant>` for row `i`; absent cells are `null` |

### Selection and row operations

`select(names)` and `drop(names)` build a new frame that shares the same
`Series` objects. `head(n)`, `tail(n)`, `filter(mask)`, and
`sortBy(name, ascending)` copy. `filter` requires a mask whose length equals
`rowCount()`; `sortBy` is a stable sort with nulls last in both directions.

### Grouping

`groupBy(name)` returns `ArrayList<Group>`, where each `Group` has a `key` and
a copied sub-`DataFrame`. Groups keep first-seen order. `aggregate(groups,
valueColumn, agg)` reduces each group, and `groupAggregate(by, valueColumn,
agg)` does both in one call. Supported aggregates are `sum`, `mean`, `min`,
`max`, and `count`.

```titrate
let sums: DataFrame = df.groupAggregate("dept", "amount", "sum");
// columns: "key" and "sum_amount"
```

### Joins

`join(other, on, how)` supports `"inner"` and `"left"`. The key column appears
once (from the left frame); colliding right-side column names get a `_right`
suffix. Matching uses the same normalized cell key as grouping, so `1` and
`1.0` match.

```titrate
let joined: DataFrame = left.join(right, "id", "left");
```

### Concat

`concat(other)` stacks rows, aligning by column name. A column missing on one
side becomes `null` for those rows.

### Describe

`describe()` returns a frame with a `stat` column plus one column per numeric
column, holding `count`, `missing`, `mean`, `min`, `max`, and `std`.

## Ownership semantics

The layer hands out live references where it can and copies when it builds a
new shape.

| Operation | Result |
|---|---|
| `Series.valuesRef()`, `Series.get(i)` | Live backing storage / cell reference |
| `DataFrame.column`, `columnAt`, `names` | Live reference |
| `DataFrame.select`, `drop` | New frame sharing the same `Series` objects |
| `Series` transforms (`map`, `filter`, `sort`, `unique`, `head`, …) | New `Series` with cells copied into a fresh `ArrayList` |
| `DataFrame` `filter`, `sortBy`, `head`, `tail`, `join`, `concat`, `groupBy` | Copied |

Copying a `Series` copies the cell list; the cell values themselves are shared
and never deep-copied. Mutating a cell object obtained from a copied column
therefore affects both. If you need independent cells, copy the underlying
value yourself.

## CSV round-trip

```titrate
let text: string = df.toCSV();
let back: DataFrame = DataFrame.fromCSV(text);

df.writeCSV("out.csv");
let fromFile: DataFrame = DataFrame.readCSV("out.csv");
```

`toCSV` quotes fields that contain a comma, a double quote, a newline, or a
carriage return, doubling embedded quotes. `fromCSV` treats the first non-empty
line as the header and types each cell with `Series.parseCell`: blank text is
missing (`null`), `true`/`false` are bools, integer-looking text is `int`,
decimal-looking text is `double`, and anything else stays a `string`. Quoted
fields may contain commas and doubled quotes.

## Known limits

- **Empty strings do not round-trip.** `parseCell` maps blank text to `null`,
  so a cell holding `""` is written as an empty field and reads back as
  missing. If you need to distinguish empty from missing, encode it yourself
  (for example a sentinel string).
- **Embedded newlines are not supported on read.** `fromCSV` splits the text on
  `\n` before parsing fields, so a quoted field containing a newline will be
  split across records even though `toCSV` quotes it correctly. One record per
  line is the supported format.
- **Ragged columns.** A `DataFrame` allows columns of different lengths.
  `rowCount()` is the longest column, and `row(i)` / `toCSV` read `null` past a
  shorter column's end. When reading CSV, rows shorter than the header are
  padded with `null`. This is deliberate but means a frame is not a strict
  rectangle unless you keep every column the same length.

Other behaviors worth knowing: `min`/`max` on a mixed-kind column use a total
order that compares numbers numerically, strings lexically, and everything else
by formatted text. Integer division by zero in Series arithmetic yields
`null`, not an error.
