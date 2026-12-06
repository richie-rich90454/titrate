# jsonpointer

The `tt.json.JsonPointer` module implements RFC 6901 JSON Pointer get and set over `JsonValue` as pure functions.

```titrate
import tt::json::JsonPointer;
```

## API

| Signature | Description |
|---|---|
| `pointerGet(data: JsonValue, pointer: string): JsonValue` | Value addressed by `pointer`; `""` returns `data` itself, a missing path returns JSON null. |
| `pointerSet(data: JsonValue, pointer: string, value: JsonValue): JsonValue` | Copy of `data` with the addressed value replaced; `""` returns `value`. |

## Example

```titrate
let obj: HashMap<string, JsonValue> = new HashMap<string, JsonValue>();
obj.put("x", JsonValue.ofStr("hi"));
let arr: ArrayList<JsonValue> = new ArrayList<JsonValue>();
arr.add(JsonValue.ofNum(10.0));
arr.add(JsonValue.ofNum(20.0));
obj.put("list", JsonValue.ofArray(arr));
let data: JsonValue = JsonValue.ofObject(obj);

let first: JsonValue = pointerGet(data, "/list/0");   // 10
let updated: JsonValue = pointerSet(data, "/list/1", JsonValue.ofNum(99.0));
let changed: JsonValue = pointerGet(updated, "/list/1");  // 99
```

## Notes

- Tokens are unescaped: `~1` means `/` and `~0` means `~`.
- A pointer that does not start with `/` is treated like the root pointer, so no tokens are produced.
- `pointerSet` replaces existing object keys and in-range array indices. It does not create missing keys or extend arrays; out-of-range targets are left unchanged.
- Set operations return a deep copy; the original `data` is never mutated.
