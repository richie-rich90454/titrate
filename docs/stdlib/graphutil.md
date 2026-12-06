# graphutil

`tt.util.GraphUtil` is an adjacency-list graph with optional edge weights, supporting directed or undirected mode and BFS shortest paths.

```titrate
import tt.util.GraphUtil;
```

## API

| Signature | Description |
|-----------|-------------|
| `new GraphUtil(directed: bool)` | Create an empty graph. |
| `addVertex(v: string): void` | Add a vertex. |
| `addEdge(u: string, v: string, weight: double): void` | Add an edge (adds both endpoints). |
| `removeVertex(v: string): void` | Remove a vertex and all its edges. |
| `removeEdge(u: string, v: string): void` | Remove an edge. |
| `neighbors(v: string): ArrayList<string>` | Neighbours of `v` (empty if absent). |
| `degree(v: string): int` | Degree of `v`. |
| `hasVertex(v: string): bool` | Whether `v` exists. |
| `hasEdge(u: string, v: string): bool` | Whether an edge exists. |
| `vertexCount(): int` / `edgeCount(): int` | Counts. |
| `shortestPath(g: GraphUtil, from: string, to: string): ArrayList<string>` | BFS path (static-style helper taking the graph). |
| `vertices(): ArrayList<string>` | All vertices. |
| `edges(): ArrayList<Pair<string, string>>` | All edges as pairs. |

## Example

```titrate
import tt.util.GraphUtil;

let g = new GraphUtil(false);
g.addEdge("a", "b", 1.0);
g.addEdge("b", "c", 1.0);

let path = g.shortestPath(g, "a", "c"); // [a, b, c]
io::println(Integer.toString(g.vertexCount())); // 3
io::println(Integer.toString(g.edgeCount()));   // 2
```

## Notes

- `addEdge` ignores duplicate edges but overwrites the stored weight for that pair.
- In undirected mode each edge is stored in both directions and `edgeCount` halves the total.
- `shortestPath` is BFS and ignores weights; it returns an empty list when no path exists.
- `hasEdge(u, v)` checks only the `u -> v` direction even in undirected graphs.
