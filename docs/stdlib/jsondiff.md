# jsondiff

The `tt.json.JsonDiff` module computes a simple structural diff over `JsonValue`, reporting the JSON Pointer paths that differ.

```titrate
import tt::json::JsonDiff;
```

## API

| Signature | Description |
|---|---|
| `structuralDiff(a: JsonValue, b: JsonValue): ArrayList<string>` | JSON Pointer paths at which `a` and `b` differ; empty when equal. |

## Example

```titrate
let a: HashMap<string, JsonValue> = new HashMap<string, JsonValue>();
a.put("x", JsonValue.ofNum(1.0));
a.put("y", JsonValue.ofNum(2.0));
let b: HashMap<string, JsonValue> = new HashMap<string, JsonValue>();
b.put("x", JsonValue.ofNum(5.0));
b.put("y", JsonValue.ofNum(2.0));

let paths: ArrayList<string> = structuralDiff(JsonValue.ofObject(a), JsonValue.ofObject(b));
io::println(Integer.toString(paths.size()));  // 1
io::println(paths.get(0));                    // /x
```

## Notes

- Differences at the root use the empty path `""`.
- Object keys present on only one side are reported at their key path; arrays report differing indices and any index beyond the shorter length.
- Keys are escaped in pointer form (`~` to `~0`, `/` to `~1`).
- This only reports paths; it does not generate a patch document.
