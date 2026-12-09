# BellmanFord

Single-source shortest paths with negative edge weights.

```titrate
import tt::algo::BellmanFord;
```

## API

| Signature | Description |
|---|---|
| `bellmanFordExt(adj: HashMap<int, ArrayList<int>>, start: int, weight: fn(int, int): double): (HashMap<int, double>, bool)` | Returns the distance map and whether a reachable negative cycle exists. |

## Example

```titrate
import tt::algo::BellmanFord;
import tt::util::ArrayList;
import tt::util::HashMap;

let g: HashMap<int, ArrayList<int>> = new HashMap<int, ArrayList<int>>();
g.put(0, new ArrayList<int>());
g.get(0).add(1);
g.put(1, new ArrayList<int>());

let weights: fn(int, int): double = fn(u: int, v: int): double {
    return u == 0 ? 4.0 : 1.0;
};
let (dist, negative) = bellmanFordExt(g, 0, weights);
io::println(Double.toString(dist.get(1)));   // 4
io::println(Boolean.toString(negative));     // false
```

## Notes

- `adj` maps a vertex to its outgoing neighbors; vertices that appear only as targets are still included.
- Unreachable vertices keep the sentinel `INF` (999999999.0).
- `start` is added to the vertex set if it is absent.
- A reachable negative cycle makes the second tuple element true; distances are then not meaningful.
- O(V*E) time, O(V) space beyond the graph itself.
