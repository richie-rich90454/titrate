# TarjanScc

Tarjan's strongly connected components over an adjacency map.

```titrate
import tt::algo::TarjanScc;
import tt::util::HashMap;
import tt::util::ArrayList;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `tarjanScc` | `tarjanScc(adj: HashMap<int, ArrayList<int>>): ArrayList<ArrayList<int>>` | Return the SCCs of the graph |

## Example

```titrate
let g: HashMap<int, ArrayList<int>> = new HashMap<int, ArrayList<int>>();
let e0: ArrayList<int> = new ArrayList<int>(); e0.add(1);
let e1: ArrayList<int> = new ArrayList<int>(); e1.add(2);
let e2: ArrayList<int> = new ArrayList<int>(); e2.add(0); e2.add(3);
g.put(0, e0);
g.put(1, e1);
g.put(2, e2);
g.put(3, new ArrayList<int>());

let sccs: ArrayList<ArrayList<int>> = tarjanScc(g);
// {0,1,2} are one component; {3} is another
```

## Notes

- Components are returned in reverse topological order.
- Vertices that appear only as neighbours are included in the traversal.
- O(V + E) time and O(V) space; recursion depth grows with the longest path, so very deep graphs may hit the stack limit.
