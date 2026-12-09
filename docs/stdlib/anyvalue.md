# AnyValue

A type-tagged dynamic value container. The caller supplies a type tag when
storing a `Variant`, and the tag drives `isType`/`typeName` introspection. It is
a small wrapper useful when a value's runtime type must travel with the value.

```titrate
import tt::datastruct::AnyValue;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init()` | Empty tag, `null` value |
| `set` | `set(typeTag: string, value: Variant): void` | Store a value and its tag |
| `get` | `get(): Variant` | Retrieve the stored value |
| `isType` | `isType(typeTag: string): bool` | Compare the stored tag |
| `typeName` | `typeName(): string` | Return the stored tag |

## Example

```titrate
import tt::datastruct::AnyValue;
import tt::lang::Variant;

let a = new AnyValue();
a.set("int", Variant.of(42));

io::println(a.typeName());            // int
io::println(Boolean.toString(a.isType("int")));   // true
io::println(Integer.toString(a.get().asInt()));   // 42

a.set("string", Variant.of("hi"));     // retag
io::println(a.typeName());            // string
```

## Notes

- The tag is not inferred: `set` records exactly the string the caller passes,
  so a wrong tag makes `isType` report a wrong type.
- `set` replaces both the tag and the value; there is no per-field update.
- A `null` value is allowed; `get()` then returns `null` while `typeName()`
  still returns the last tag (for example `"null"`).
