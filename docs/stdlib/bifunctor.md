# Bifunctor

Helpers for mapping both sides of a pair-like value. Functions work on
`Pair<A, B>` and on the built-in tuple type `(A, B)`.

```titrate
import tt::foundation::Bifunctor;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `bimapPair` | `bimapPair<A, B, C, D>(pair: Pair<A, B>, f: fn(A): C, g: fn(B): D): Pair<C, D>` | Map both sides of a `Pair` |
| `mapFirst` | `mapFirst<A, B, C>(pair: Pair<A, B>, f: fn(A): C): Pair<C, B>` | Map the first element |
| `mapSecond` | `mapSecond<A, B, C>(pair: Pair<A, B>, f: fn(B): C): Pair<A, C>` | Map the second element |
| `bimapTuple` | `bimapTuple<A, B, C, D>(pair: (A, B), f: fn(A): C, g: fn(B): D): (C, D)` | Map both sides of a tuple |

## Example

```titrate
import tt::foundation::Bifunctor;
import tt::util::Pair;

let pair = new Pair<int, string>(2, "ab");
let mapped = bimapPair<int, string, string, int>(
    pair,
    fn(a: int): string { return "n" + Integer.toString(a); },
    fn(b: string): int { return String.length(b); }
);
io::println(mapped.first);   // n2
io::println(Integer.toString(mapped.second)); // 2

let t = bimapTuple<int, int, int, int>((1, 2),
    fn(a: int): int { return a + 10; },
    fn(b: int): int { return b * 10; });
```

## Notes

- All functions are pure and return a new `Pair` or tuple; the input is not
  modified.
- `bimapTuple` destructures its argument before applying the two functions.
- Type parameters are explicit at the call site in the examples because the
  functions are fully generic.
