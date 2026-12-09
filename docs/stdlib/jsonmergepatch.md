# jsonmergepatch

The `tt.json.JsonMergePatch` module implements RFC 7386 JSON Merge Patch over `JsonValue` as a pure function.

```titrate
import tt::json::JsonMergePatch;
```

## API

| Signature | Description |
|---|---|
| `applyMergePatch(target: JsonValue, patch: JsonValue): JsonValue` | Return a new value with the patch applied. |

## Example

```titrate
let target: HashMap<string, JsonValue> = new HashMap<string, JsonValue>();
target.put("a", JsonValue.ofNum(1.0));
target.put("b", JsonValue.ofNum(2.0));

let patch: HashMap<string, JsonValue> = new HashMap<string, JsonValue>();
patch.put("a", JsonValue.ofNum(9.0));
patch.put("b", JsonValue.ofNull());  // deletes b

let result: JsonValue = applyMergePatch(JsonValue.ofObject(target), JsonValue.ofObject(patch));
io::println(Double.toString(result.get("a").asNumber()));  // 9.0
io::println(Boolean.toString(result.hasKey("b")));         // false
```

## Notes

- A `null` in an object patch removes that key.
- A non-object patch replaces the target outright.
- The target and patch are not mutated; the result is a deep copy.
- Arrays are replaced as a whole, as the RFC specifies.
