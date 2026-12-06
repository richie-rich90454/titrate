# Choosing a Collection

The everyday collections live in `tt::util` (`ArrayList`, `HashMap`, `HashSet`, `Queue`, and friends). `tt::datastruct` holds the specialized structures you reach for when a plain list or map cannot express the shape of the problem: ordering, prefix lookup, range aggregation, connectivity, spatial overlap, and so on.

Start with `tt::util`. Move to `tt::datastruct` when you need a specific access pattern, not just storage.

## Decision table

| Structure | File under `lib/tt/datastruct/` | Backing shape | Cost as implemented | Reach for it when |
|---|---|---|---|---|
| `Vector<T>` | `Vector.tr` | `ArrayList` plus explicit capacity tracking | index `get`/`set` O(1); `add` amortized O(1); `insertElementAt`/`remove` O(n) | you want a growable indexed buffer and care about capacity |
| `RingBuffer<T>` | `RingBuffer.tr` | fixed circular array | `push`/`pop`/`peek` O(1); oldest entry overwritten when full | bounded history, streaming windows |
| `BinaryHeap<E>` | `BinaryHeap.tr` | array heap with a caller comparator | `push`/`pop` O(log n); `peek` O(1) | priority order with a custom comparator |
| `BTreeMap<V>` | `BTreeMap.tr` | `BTree` for int key order plus `HashMap` for values | `put`/`get`/`remove` O(log n); `keys()` in order | int-keyed map that must stay ordered |
| `SkipList<K, V>` | `SkipList.tr` | probabilistic multi-level linked list, `maxLevel` 16 | expected O(log n) `put`/`get`/`remove` | ordered map without rebalancing |
| `SortedSet<E>` | `SortedSet.tr` | sorted `ArrayList` plus `HashMap` membership index | `contains` O(1); `add`/`remove` O(n) | small ordered set with fast membership |
| `TrieMap<V>` | `TrieMap.tr` | one node per character, edge maps per node | `put`/`get`/`remove` O(k) in key length | keys share prefixes |
| `SegmentTree` | `SegmentTree.tr` | array tree with an associative combine function | `build` O(n); `update`/`query` O(log n) | range aggregates over ints |
| `UnionFindExt<E>` | `UnionFindExt.tr` | dense ids plus `HashMap`, path compression, union by rank | near O(1) amortized `union`/`find` | connectivity and component sizes |
| `SparseSet` | `SparseSet.tr` | sparse index array plus dense array | `insert`/`remove`/`contains` O(1); dense iteration | small integer universe needing O(1) membership and compact iteration |
| `BloomFilterExt` | `BloomFilterExt.tr` | counting counters with `numHashes` hashes | `add`/`contains` O(h) in hash count | cheap approximate membership where false positives are acceptable |
| `WeightedGraph` | `WeightedGraph.tr` | adjacency `HashMap` plus weight `HashMap` | `addEdge` expected O(1); Dijkstra O(V^2) | small directed weighted graphs |
| `RTree` | `RTree.tr` | tree of minimum bounding rectangles, `maxEntries` per node | overlap search prunes by MBR | 2D rectangle intersection queries |

The costs above describe what the source does. `SparseSet.tr` states O(1) membership in its header comment; `WeightedGraph.tr` states O(V^2) Dijkstra in its header comment. Others follow from the backing structure shown in each file.

## Sequences and buffers

`Vector` wraps `ArrayList` and doubles its capacity when it fills. `RingBuffer` is the fixed-capacity choice: once full, `push` overwrites the oldest item.

```titrate
import tt::datastruct::Vector;
import tt::datastruct::RingBuffer;

let v: Vector<int> = new Vector<int>(2);
v.add(10);
v.add(20);
v.add(30);                 // capacity doubles from 2 to 4
let first: int = v.get(0);

let ring: RingBuffer<int> = new RingBuffer<int>(3);
ring.push(1);
ring.push(2);
ring.push(3);
ring.push(4);              // full: overwrites 1
let next: int = ring.pop(); // 2
```

## Priority queues

`BinaryHeap` takes a comparator, so the same class serves min-heaps and max-heaps. `peek` and `pop` return `null` on an empty heap.

```titrate
import tt::datastruct::BinaryHeap;

let cmp: fn(int, int): int = fn(a: int, b: int): int {
    if (a < b) { return -1; }
    if (a > b) { return 1; }
    return 0;
};
let heap: BinaryHeap<int> = new BinaryHeap<int>(cmp);
heap.push(5);
heap.push(1);
let smallest: int = heap.pop(); // 1
```

## Ordered maps and sets

`BTreeMap` keeps int keys ordered through `BTree` while values live in a `HashMap`. `SkipList` gets ordering from probabilistic levels supplied by your own level generator. `SortedSet` keeps a sorted list and a membership hash; because insertion scans the list, it is best for small sets.

```titrate
import tt::datastruct::BTreeMap;
import tt::datastruct::SkipList;
import tt::datastruct::SortedSet;

let counts: BTreeMap<string> = new BTreeMap<string>(4);
counts.put(2, "two");
counts.put(1, "one");
let orderedKeys = counts.keys(); // 1, 2

let level: fn(): int = fn(): int { return 2; };
let index: SkipList<string, int> = new SkipList<string, int>(level);
index.put("b", 2);
index.put("a", 1);
let firstKey: string = index.first(); // "a"

let setCmp: fn(int, int): int = fn(a: int, b: int): int {
    if (a < b) { return -1; }
    if (a > b) { return 1; }
    return 0;
};
let ordered: SortedSet<int> = new SortedSet<int>(setCmp);
ordered.add(3);
ordered.add(1);
let smallest: int = ordered.first(); // 1
```

## Prefix lookup

`TrieMap` stores a value at each terminal node, so lookup cost depends on key length rather than entry count. Empty strings are valid keys.

```titrate
import tt::datastruct::TrieMap;

let routes: TrieMap<string> = new TrieMap<string>();
routes.put("/api/users", "users");
routes.put("/api/orders", "orders");
let handler: string = routes.get("/api/users");
```

## Range aggregation

`SegmentTree` takes an associative `combine` function and an identity value. Build it once from a list, then update a position or query an inclusive range.

```titrate
import tt::datastruct::SegmentTree;
import tt::util::ArrayList;

let add: fn(int, int): int = fn(a: int, b: int): int { return a + b; };
let tree: SegmentTree = new SegmentTree(add, 0);
let values: ArrayList<int> = new ArrayList<int>();
values.add(3);
values.add(1);
values.add(4);
tree.build(values);
let total: int = tree.query(0, 2); // 8
tree.update(1, 5);
```

## Connectivity

`UnionFindExt` handles arbitrary element types: it maps values to dense ids, compresses paths on `find`, and unions by rank.

```titrate
import tt::datastruct::UnionFindExt;

let uf: UnionFindExt<string> = new UnionFindExt<string>();
uf.add("a");
uf.add("b");
uf.union("a", "b");
let same: bool = uf.connected("a", "b"); // true
let size: int = uf.componentSize("a");   // 2
```

## Integer-universe sets

`SparseSet` is the fast membership choice for a fixed integer universe. Removal swaps in the last dense key, so the dense array stays compact for iteration. `BloomFilterExt` trades exactness for memory: a counting Bloom filter supports removal and can report false positives, never false negatives for items still present.

```titrate
import tt::datastruct::SparseSet;
import tt::datastruct::BloomFilterExt;

let active: SparseSet = new SparseSet(100);
active.insert(42);
active.insert(7);
let has: bool = active.contains(42); // true
active.remove(42);
let dense: int = active.denseAt(0);  // 7

let seen: BloomFilterExt = new BloomFilterExt(1000, 4);
seen.add("alpha");
let maybe: bool = seen.contains("alpha"); // true
seen.remove("alpha");
```

## Graphs

`WeightedGraph` is a directed weighted adjacency map. Vertices are strings, and `shortestPathDijkstra` returns the path as a list of vertices.

```titrate
import tt::datastruct::WeightedGraph;

let g: WeightedGraph = new WeightedGraph();
g.addEdge("A", "B", 1.5);
g.addEdge("B", "C", 2.0);
let path = g.shortestPathDijkstra("A", "C");
```

## Spatial indexes

`RTree` indexes rectangles and returns the ids whose MBRs intersect the query rectangle.

```titrate
import tt::datastruct::RTree;

let index: RTree = new RTree(4);
index.insert(0.0, 0.0, 2.0, 2.0, 1);
index.insert(10.0, 10.0, 12.0, 12.0, 2);
let hits = index.search(1.0, 1.0, 3.0, 3.0); // contains id 1
```

## See also

- [Standard library](stdlib.md) for the module inventory.
- [Testing guide](testing-guide.md) for the self-tests each of these files carries.
