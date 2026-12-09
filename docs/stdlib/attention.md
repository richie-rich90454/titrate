# Attention

Scaled dot-product self/cross attention with learned query, key, and value
projections. Projection matrices are initialized deterministically, so results
are reproducible across runs.

```titrate
import tt::ml::Attention;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init(dim: int)` | Create projections for `dim`-wide vectors |
| `setQuery` | `setQuery(i: int, j: int, value: double): void` | Set a query weight |
| `setKey` | `setKey(i: int, j: int, value: double): void` | Set a key weight |
| `setValue` | `setValue(i: int, j: int, value: double): void` | Set a value weight |
| `weights` | `weights(queries: ArrayList<ArrayList<double>>, keys: ArrayList<ArrayList<double>>): ArrayList<ArrayList<double>>` | Attention weights per query |
| `forward` | `forward(queries: ArrayList<ArrayList<double>>, keys: ArrayList<ArrayList<double>>, values: ArrayList<ArrayList<double>>): ArrayList<ArrayList<double>>` | Weighted value aggregation |

Public fields: `dim`, `wq`, `wk`, `wv`, `lastWeights`.

## Example

```titrate
import tt::ml::Attention;
import tt::util::ArrayList;

let q = new ArrayList<ArrayList<double>>();
let row = new ArrayList<double>();
row.add(1.0); row.add(0.0);
q.add(row);

let attention = new Attention(2);
attention.setQuery(0, 0, 1.0);
attention.setKey(0, 0, 1.0);
attention.setValue(0, 0, 1.0);

let w = attention.weights(q, q);       // one softmax row
let out = attention.forward(q, q, q);  // one aggregated row
io::println(Double.toString(w.get(0).get(0)));
```

## Notes

- Scores are scaled by `sqrt(dim)` before the per-row softmax.
- `weights` stores its output in `lastWeights`, which `forward` also updates by
  calling `weights`.
- `forward` allocates output rows of width `dim`; value rows narrower than
  `dim` leave the remaining entries at 0.
- Projection matrices start from a small deterministic pattern, not random
  values; use the `set*` methods to supply real weights.
