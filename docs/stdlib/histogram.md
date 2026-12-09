# Histogram

Bins a sample of doubles into per-bin counts. A `Histogram` holds bin edges (one more than the bin count) and the count for each bin.

```titrate
import tt.statistics.Histogram;
```

## API

| Signature | Description |
|---|---|
| `histogram(data: ArrayList<double>, bins: int): Histogram` | Uniform-width bins over the data range. |
| `histogramWithEdges(data: ArrayList<double>, edges: ArrayList<double>): Histogram` | Bins using caller-supplied edges. |
| `Histogram.edges: ArrayList<double>` | Bin edges; length is `bins + 1`. |
| `Histogram.counts: ArrayList<int>` | Observation count per bin. |
| `Histogram.init(edges: ArrayList<double>, counts: ArrayList<int>)` | Construct a histogram directly. |
| `Histogram.bins(): int` | Number of bins. |
| `Histogram.total(): int` | Total observations counted. |
| `Histogram.maxCount(): int` | Largest bin count. |
| `Histogram.binIndex(value: double): int` | Bin index for a value; the last bin is closed on the right. |
| `Histogram.density(): ArrayList<double>` | Per-bin density `count / (total * width)`. |

## Example

```titrate
let d: ArrayList<double> = new ArrayList<double>();
d.add(1.0); d.add(2.0); d.add(2.0); d.add(3.0); d.add(4.0);

let h: Histogram = histogram(d, 2);
let n: int = h.total();          // 5
let widest: int = h.maxCount();  // 3

let edges: ArrayList<double> = new ArrayList<double>();
edges.add(1.0); edges.add(2.5); edges.add(4.0);
let h2: Histogram = histogramWithEdges(d, edges);
let density: ArrayList<double> = h2.density();
```

## Notes

- `histogram` returns an empty histogram when `data` is empty or `bins <= 0`.
- A degenerate range where all values are equal is widened by `1.0` so the width stays positive.
- `histogramWithEdges` drops values outside `[first edge, last edge]` and returns an empty result when fewer than two edges are supplied.
- `density()` returns an empty list when there are no observations; zero-width bins report `0.0`.
- `histogram` costs `O(n)` time; `histogramWithEdges` costs `O(n * bins)`.
