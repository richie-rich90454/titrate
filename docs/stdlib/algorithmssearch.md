# AlgorithmsSearch

Searching, comparison, partition, sampling, and parallel-policy utilities for
`ArrayList`, modeled on the C++ `<algorithm>` header. Generic functions take a
type parameter; comparator-based variants accept `fn(T, T): int`.

```titrate
import tt::algorithms::AlgorithmsSearch;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `minmax` | `minmax<T>(a: T, b: T): Pair<T, T>` | `(min, max)` of two values |
| `minmaxElement` | `minmaxElement<T>(list: ArrayList<T>): Pair<T, T>` | `(min, max)` of a list |
| `adjacentFind` | `adjacentFind<T>(list: ArrayList<T>): int` | First index of equal neighbors, or -1 |
| `equal` | `equal<T>(list1: ArrayList<T>, list2: ArrayList<T>): bool` | Element-wise equality |
| `isPermutation` | `isPermutation<T>(list1: ArrayList<T>, list2: ArrayList<T>): bool` | Same elements, any order |
| `mismatch` | `mismatch<T>(list1: ArrayList<T>, list2: ArrayList<T>): Pair<int, int>` | First differing indices, or `(-1, -1)` |
| `search` | `search<T>(haystack: ArrayList<T>, needle: ArrayList<T>): int` | First subsequence match, or -1 |
| `searchN` | `searchN<T>(list: ArrayList<T>, count: int, value: T): int` | First run of `count` values, or -1 |
| `findEnd` | `findEnd<T>(haystack: ArrayList<T>, needle: ArrayList<T>): int` | Last subsequence match, or -1 |
| `findFirstOf` | `findFirstOf<T>(haystack: ArrayList<T>, needles: ArrayList<T>): int` | First element in `needles`, or -1 |
| `generateN` | `generateN<T>(list: ArrayList<T>, n: int, gen: fn(): T): void` | Overwrite first `n` with generated values |
| `reduce` | `reduce<T>(list: ArrayList<T>, init: T, op: fn(T, T): T): T` | Left fold |
| `transformReduce` | `transformReduce<T, R>(list: ArrayList<T>, init: R, transform: fn(T): R, reduce: fn(R, R): R): R` | Map then fold |
| `sortWith` | `sortWith<T>(list: ArrayList<T>, cmp: fn(T, T): int): ArrayList<T>` | Stable merge sort |
| `stableSortWith` | `stableSortWith<T>(list: ArrayList<T>, cmp: fn(T, T): int): ArrayList<T>` | Alias of `sortWith` |
| `binarySearchWith` | `binarySearchWith<T>(list: ArrayList<T>, key: T, cmp: fn(T, T): int): int` | Index or `-(insertion point + 1)` |
| `nthElement` | `nthElement<T>(list: ArrayList<T>, n: int): void` | Partition around sorted position `n` |
| `stablePartition` | `stablePartition<T>(list: ArrayList<T>, predicate: fn(T): bool): int` | Matching elements first; returns split |
| `partitionPoint` | `partitionPoint<T>(list: ArrayList<T>, predicate: fn(T): bool): int` | First index failing predicate |
| `isPartitioned` | `isPartitioned<T>(list: ArrayList<T>, predicate: fn(T): bool): bool` | Range is partitioned |
| `copyIf` | `copyIf<T>(list: ArrayList<T>, predicate: fn(T): bool): ArrayList<T>` | Copy matching elements |
| `copyN` | `copyN<T>(list: ArrayList<T>, n: int): ArrayList<T>` | Copy first `n` elements |
| `removeCopyIf` | `removeCopyIf<T>(list: ArrayList<T>, predicate: fn(T): bool): ArrayList<T>` | Copy non-matching elements |
| `isSorted` | `isSorted<T>(list: ArrayList<T>): bool` | Ascending order check |
| `isSortedUntil` | `isSortedUntil<T>(list: ArrayList<T>): int` | First index breaking order |
| `isSortedWith` | `isSortedWith<T>(list: ArrayList<T>, cmp: fn(T, T): int): bool` | Sorted per comparator |
| `sample` | `sample<T>(list: ArrayList<T>, n: int): ArrayList<T>` | Sample without replacement |
| `sampleWithReplacement` | `sampleWithReplacement<T>(list: ArrayList<T>, n: int): ArrayList<T>` | Sample with replacement |
| `partialSortCopy` | `partialSortCopy<T>(list: ArrayList<T>, result: ArrayList<T>): void` | Copy smallest `result.size()` sorted |
| `partialSortCopyWith` | `partialSortCopyWith<T>(list: ArrayList<T>, result: ArrayList<T>, cmp: fn(T, T): int): void` | Comparator variant |
| `sortWithPolicy` | `sortWithPolicy<T>(policy: ExecutionPolicy, arr: ArrayList<T>): ArrayList<T>` | Policy-tagged sort |
| `stableSortWithPolicy` | `stableSortWithPolicy<T>(policy: ExecutionPolicy, arr: ArrayList<T>): ArrayList<T>` | Policy-tagged stable sort |
| `transformWithPolicy` | `transformWithPolicy<T, U>(policy: ExecutionPolicy, arr: ArrayList<T>, fn: fn(T): U): ArrayList<U>` | Policy-tagged transform |
| `forEachWithPolicy` | `forEachWithPolicy<T>(policy: ExecutionPolicy, arr: ArrayList<T>, fn: fn(T): void): void` | Policy-tagged forEach |
| `reduceWithPolicy` | `reduceWithPolicy<T>(policy: ExecutionPolicy, list: ArrayList<T>, init: T, op: fn(T, T): T): T` | Policy-tagged reduce |
| `transformReduceWithPolicy` | `transformReduceWithPolicy<T, R>(policy: ExecutionPolicy, list: ArrayList<T>, init: R, transform: fn(T): R, reduce: fn(R, R): R): R` | Policy-tagged transform-reduce |
| `isParallelPolicy` | `isParallelPolicy(policy: ExecutionPolicy): bool` | Whether the policy requests parallelism |

## Example

```titrate
import tt::algorithms::AlgorithmsSearch;
import tt::util::ArrayList;

let list = new ArrayList<int>();
list.add(3); list.add(1); list.add(4); list.add(1); list.add(5);

let mm = AlgorithmsSearch.minmaxElement(list);        // (1, 5)
let sorted = AlgorithmsSearch.sortWith<int>(list,
    fn(a: int, b: int): int { return a - b; });        // [1, 1, 3, 4, 5]
let idx = AlgorithmsSearch.binarySearchWith<int>(sorted, 4,
    fn(a: int, b: int): int { return a - b; });        // 3
let picked = AlgorithmsSearch.sample(list, 2);         // 2 random elements
let small = new ArrayList<int>();
small.add(0); small.add(0);
AlgorithmsSearch.partialSortCopy(list, small);         // small = [1, 1]
```

## Notes

- The `*WithPolicy` overloads are advisory: because `ArrayList` is not
  thread-safe, they dispatch to the sequential implementations. They exist so
  code ported from C++17 compiles unchanged.
- `binarySearchWith` returns `-(insertion point + 1)` when the key is absent,
  matching C++ `lower_bound` conventions.
- `nthElement` and `stablePartition` mutate the list in place; `sortWith`,
  `sample`, `copyIf`, and the copy variants return new lists.
- `sample` copies the source before shuffling, so the caller's list is not
  modified; `sampleWithReplacement` draws from a fresh `Random`.
