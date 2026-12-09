# BipartiteGraph

An undirected graph with an explicit two-colouring. Vertices are strings; every call to `addEdge` recolours all components with a BFS, so `color()` and `isBipartite()` always reflect the current edge set. A graph is bipartite when no edge joins two vertices of the same colour.

```titrate
import tt::datastruct::BipartiteGraph;
import tt::util::ArrayList;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init()` | Create an empty graph. |
| `addVertex` | `addVertex(v: string): void` | Add a vertex if absent. |
| `addEdge` | `addEdge(a: string, b: string): void` | Add an undirected edge, adding both endpoints if needed. |
| `size` | `size(): int` | Number of vertices. |
| `color` | `color(v: string): int` | Colour of a vertex (0 or 1), or -1 if unknown. |
| `isBipartite` | `isBipartite(): bool` | True when the current graph is 2-colourable. |
| `neighbors` | `neighbors(v: string): ArrayList<string>` | Adjacent vertices; empty list for an unknown vertex. |

## Example

```titrate
let g: BipartiteGraph = new BipartiteGraph();
g.addEdge("a", "b");
g.addEdge("b", "c");
g.addEdge("c", "d");

io::println(Boolean.toString(g.isBipartite())); // true
io::println(Integer.toString(g.color("a")));    // 0
io::println(Integer.toString(g.color("b")));    // 1

g.addEdge("a", "c"); // odd cycle
io::println(Boolean.toString(g.isBipartite())); // false
```

## Notes

- `color()` returns -1 for a vertex that has never been added.
- Recolouring runs on every mutation, so `addEdge` is O(V + E).
- There is no vertex or edge removal.
- `neighbors()` returns the internal adjacency list; mutating it affects the graph.
