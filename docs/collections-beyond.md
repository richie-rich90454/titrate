# Collections beyond the Java/C++/Python union

These are additive Phase 15 (ROADMAP section 21) collection types: none of the
three reference libraries supplies them as a standard type, so Titrate adds them
for concrete use cases rather than novelty. Each entry gives the single line
required by the roadmap explaining why the Java/C++/Python union does not
already cover it.

Source paths:

- `lib/tt/util/PersistentMap.tr`
- `lib/tt/datastruct/PersistentTrie.tr`
- `lib/tt/datastruct/ImmutableList.tr`
- `lib/tt/datastruct/ImmutableSet.tr`
- `lib/tt/datastruct/ImmutableDict.tr`
- `lib/tt/datastruct/ArenaMap.tr`
- `lib/tt/datastruct/CapabilityCollection.tr`
- `lib/tt/datastruct/OrderedMultiDict.tr`
- `lib/tt/datastruct/SequencedMap.tr`
- `lib/tt/datastruct/LinkedHashMap.tr`
- `lib/tt/datastruct/PersistentSet.tr`
- `lib/tt/datastruct/PersistentQueue.tr`
- `lib/tt/datastruct/PersistentVector.tr`
- `lib/tt/datastruct/PersistentStack.tr`
- `lib/tt/datastruct/ArenaList.tr`
- `lib/tt/datastruct/ArenaSet.tr`
- `lib/tt/datastruct/ArenaQueue.tr`
- `lib/tt/datastruct/CapabilityList.tr`
- `lib/tt/datastruct/CapabilityMap.tr`
- `lib/tt/datastruct/CapabilitySet.tr`
- `lib/tt/datastruct/DeterministicMap.tr`
- `lib/tt/datastruct/OrderedMultiSet.tr`
- `lib/tt/datastruct/SortedMultiMap.tr`
- `lib/tt/datastruct/ConcurrentSet.tr`
- `lib/tt/datastruct/BinaryHeap.tr`
- `lib/tt/datastruct/MinMaxHeap.tr`
- `lib/tt/datastruct/SparseArray.tr`
- `lib/tt/datastruct/IntervalMap.tr`

The machine-readable version of this list, with the exact one-line text used by
the `BeyondTypes.tr` self-test, is `lib/tt/datastruct/BeyondTypes.tr`.

## Why each type is outside the three-library union

- **PersistentMap** — Java/C++/Python unmodifiable maps freeze one instance; none returns a new version from put/remove that leaves the old map intact.
- **PersistentTrie** — Java/C++/Python maps mutate in place; none shares untouched subtrees so an update preserves every earlier version.
- **ImmutableList** — Java/C++/Python read-only views can still observe edits to the source; this list snapshots the input so cross-module use is safe.
- **ImmutableSet** — Java/C++/Python frozen sets are language built-ins with no Titrate snapshot-from-ArrayList constructor for cross-module values.
- **ImmutableDict** — Java/C++/Python unmodifiable maps wrap a live map; this dict copies entries so later source puts cannot be observed.
- **ArenaMap** — Java/C++/Python maps allocate each entry independently; none bounds all entries by one owned, resettable arena with explicit exhaustion.
- **CapabilityCollection** — Java/C++/Python collections guard the container, not each element; none makes every read require that element's own capability.
- **OrderedMultiDict** — Java/C++/Python multi-maps either drop duplicate keys or lose insertion order; none keeps every duplicate value in insertion order.
- **SequencedMap** — Java/C++/Python dicts have no putFirst/putLast with a live reversed view; no standard type exposes sequencing as a first-class map operation.
- **LinkedHashMap** — Java/C++/Python split insertion-order and access-order behavior across different types; this map exposes both in one deterministic container.
- **PersistentSet** — Java/C++/Python libraries lack a set whose update preserves every prior version.
- **PersistentQueue** — No standard queue keeps earlier versions alive after dequeue.
- **PersistentVector** — No standard indexed sequence is copy-on-write with preserved versions.
- **PersistentStack** — No standard stack retains prior versions after pop.
- **ArenaList** — Java/C++/Python lists allocate per element and cannot release all entries in one bounded, explicit operation.
- **ArenaSet** — Standard sets grow without a single explicit, bounded release point.
- **ArenaQueue** — Standard queues cannot reclaim all buffered entries at once with an explicit capacity contract.
- **CapabilityList** — Standard collections guard the container, not each element.
- **CapabilityMap** — Standard maps guard the container, not each keyed value.
- **CapabilitySet** — Standard sets guard the container, not each member.
- **DeterministicMap** — Standard hash maps expose no guaranteed cross-run iteration order.
- **OrderedMultiSet** — Standard multisets either drop insertion order or expose no per-value counts with stable output.
- **SortedMultiMap** — Standard sorted maps reject duplicate keys; this keeps all values per key.
- **ConcurrentSet** — Standard sets hand out live internal views that can be mutated during iteration.
- **BinaryHeap** — PriorityQueue exists, but no dedicated binary heap exposes the comparator and a deterministic array layout.
- **MinMaxHeap** — No standard heap exposes O(1) min and max peeks without a second wrapper.
- **SparseArray** — Arrays allocate the whole index range; a plain HashMap gives no stable insertion-order key enumeration.
- **IntervalMap** — Standard maps cannot key by a range and answer point lookups directly.
