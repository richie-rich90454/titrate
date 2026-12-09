# GraphFlow

Max flow, bipartite matching, Euler tour, Hamiltonian path, and graph coloring over `Graph`.

```titrate
import tt::algo::GraphFlow;
import tt::algo::Graph;
import tt::util::Pair;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `maxFlow` | `maxFlow(g: Graph, source: int, sink: int): double` | Maximum flow (Edmonds-Karp) |
| `bipartiteMatching` | `bipartiteMatching(g: Graph): ArrayList<Pair<int, int>>` | Matched pairs |
| `eulerTour` | `eulerTour(g: Graph, start: int): ArrayList<int>` | Euler trail vertices |
| `hamiltonianPathExists` | `hamiltonianPathExists(g: Graph): bool` | Whether a Hamiltonian path exists |
| `graphColoring` | `graphColoring(g: Graph, maxColors: int): ArrayList<int>` | Color per vertex (1-based; 0 = uncolored) |

## Example

```titrate
let g: Graph = new Graph(4, true);
g.addEdge(0, 1, 10.0);
g.addEdge(1, 3, 5.0);
g.addEdge(0, 2, 5.0);
g.addEdge(2, 3, 10.0);

let flow: double = maxFlow(g, 0, 3);   // 10.0
let colors: ArrayList<int> = graphColoring(g, 2);
```

## Notes

- `maxFlow` treats edge weights as capacities and uses BFS augmenting paths (Edmonds-Karp).
- `graphColoring` returns `1..maxColors` per vertex and an all-zero list when `maxColors` is insufficient.
- `hamiltonianPathExists` is exponential backtracking; it is not intended for large graphs.
- `eulerTour` assumes an Euler trail exists; it does not check vertex degrees.
