# GraphMst

Minimum spanning trees, topological sort, strongly connected components, cycle detection, and DAG checks over `Graph`.

```titrate
import tt::algo::GraphMst;
import tt::algo::Graph;
import tt::util::Pair;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `kruskalMst` | `kruskalMst(g: Graph): ArrayList<Pair<int, int>>` | MST edges via Kruskal |
| `primMst` | `primMst(g: Graph, start: int): ArrayList<Pair<int, int>>` | MST edges via Prim from `start` |
| `topologicalSort` | `topologicalSort(g: Graph): ArrayList<int>` | Topological order (Kahn) |
| `stronglyConnectedComponents` | `stronglyConnectedComponents(g: Graph): ArrayList<ArrayList<int>>` | SCCs (Kosaraju) |
| `cycleDetection` | `cycleDetection(g: Graph): bool` | Whether the graph has a cycle |
| `isDag` | `isDag(g: Graph): bool` | Whether the graph is acyclic |

## Example

```titrate
let g: Graph = new Graph(4, true);
g.addEdge(0, 1, 1.0);
g.addEdge(1, 2, 2.0);
g.addEdge(2, 3, 3.0);

let mst: ArrayList<Pair<int, int>> = kruskalMst(g);
let order: ArrayList<int> = topologicalSort(g);
io::println(Boolean.toString(isDag(g))); // true
```

## Notes

- Vertices are integer ids `0..vertexCount-1`; weights come from `Graph`.
- MST functions return `(u, v)` vertex pairs.
- `topologicalSort` uses Kahn's algorithm and silently omits vertices that lie on a cycle.
- `primMst` covers only the component reachable from `start`.
