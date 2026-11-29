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

`DeterministicMap` is not present in this repository and is deliberately not
invented; `SequencedMap` and `LinkedHashMap` are the real deterministic-order
map variants listed above.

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
