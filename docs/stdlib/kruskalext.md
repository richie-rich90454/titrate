# KruskalExt

Kruskal minimum spanning forest over an adjacency map with a weight callback.

```titrate
import tt::algo::KruskalExt;
import tt::util::HashMap;
import tt::util::ArrayList;
import tt::util::Pair;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `kruskalForest` | `kruskalForest(adj: HashMap<int, ArrayList<int>>, weight: fn(int, int): double): ArrayList<Pair<int, int>>` | Selected MST edges as vertex-id pairs |

## Example

```titrate
let g: HashMap<int, ArrayList<int>> = new HashMap<int, ArrayList<int>>();
let n0: ArrayList<int> = new ArrayList<int>(); n0.add(1);
let n1: ArrayList<int> = new ArrayList<int>(); n1.add(0); n1.add(2);
let n2: ArrayList<int> = new ArrayList<int>(); n2.add(1);
g.put(0, n0);
g.put(1, n1);
g.put(2, n2);

let w: fn(int, int): double = fn(u: int, v: int): double {
    return (u + v) as double;
};
let forest: ArrayList<Pair<int, int>> = kruskalForest(g, w);
```

## Notes

- Treats the adjacency as undirected and returns the MST (or a spanning forest when the graph is disconnected).
- `weight(u, v)` is called for each undirected edge as encountered.
- Uses `UnionFind`; O(E log E) time from the edge sort.
- Self-loops (`u == v`) are ignored.
