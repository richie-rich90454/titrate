# Character

Character classification, conversion, and C `<cuchar>` parity helpers. The module provides ASCII-oriented predicates on `char`, plus `Char16`/`Char32` wrappers and UTF-8/UTF-16 conversion functions (`mbrtoc32`, `mbrtoc16`, `c32rtomb`, `c16rtomb`, `c16pairRtomb`).

```titrate
import tt::lang::Character;
import tt::util::ArrayList;
```

## API

| Function | Signature | Description |
|---|---|---|
| `toString` | `toString(value: char): string` | Render a char. |
| `isDigit` | `isDigit(c: char): bool` | True for `0`-`9`. |
| `isLetter` | `isLetter(c: char): bool` | True for ASCII letters. |
| `isWhitespace` | `isWhitespace(c: char): bool` | Space, tab, newline, CR, form feed. |
| `isUpperCase` | `isUpperCase(c: char): bool` | True for `A`-`Z`. |
| `isLowerCase` | `isLowerCase(c: char): bool` | True for `a`-`z`. |
| `toUpperCase` | `toUpperCase(c: char): char` | ASCII uppercase. |
| `toLowerCase` | `toLowerCase(c: char): char` | ASCII lowercase. |
| `getNumericValue` | `getNumericValue(c: char): int` | Digit or letter value, or -1. |
| `isAlphabetic` | `isAlphabetic(c: char): bool` | Alias of ASCII letter test. |
| `isISOControl` | `isISOControl(c: char): bool` | Control codes 0-31 and 127-159. |
| `mbrtoc32` | `mbrtoc32(bytes: ArrayList<int>, startIndex: int): Mbrtoc32Result` | Decode UTF-8 to a code point. |
| `mbrtoc16` | `mbrtoc16(bytes: ArrayList<int>, startIndex: int): Mbrtoc16Result` | Decode UTF-8 to UTF-16 units. |
| `c32rtomb` | `c32rtomb(c: Char32): ArrayList<int>` | Encode a code point to UTF-8. |
| `c16rtomb` | `c16rtomb(c: Char16): ArrayList<int>` | Encode a UTF-16 unit to UTF-8. |
| `c16pairRtomb` | `c16pairRtomb(high: Char16, low: Char16): ArrayList<int>` | Encode a surrogate pair. |
| `char32At` | `char32At(s: string, charIndex: int): Char32` | Code point at a string index. |
| `char32ToString` | `char32ToString(c: Char32): string` | Char32 to string. |
| `char16ToString` | `char16ToString(c: Char16): string` | Char16 to string. |

Classes: `Char16`, `Char32`, `Mbrtoc32Result`, `Mbrtoc16Result`.

## Example

```titrate
io::println(Boolean.toString(isDigit('7')));    // true
io::println(Boolean.toString(isLetter('x')));   // true
io::println(Integer.toString(getNumericValue('c'))); // 12
io::println(toUpperCase('a'));                  // A

let bytes: ArrayList<int> = new ArrayList<int>();
bytes.add(0x41);
let r: Mbrtoc32Result = mbrtoc32(bytes, 0);
io::println(Integer.toString(r.codePoint)); // 65
```

## Notes

- The `char` predicates are ASCII-only; they do not classify full Unicode.
- `mbrtoc32` returns U+FFFD with one byte consumed on invalid input.
- `c16rtomb` encodes a lone surrogate as U+FFFD; use `c16pairRtomb` for pairs.
- `char32At` relies on the string's native character indexing.
