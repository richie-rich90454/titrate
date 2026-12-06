# template

The `tt.lang.Template` module performs minimal `${name}` placeholder substitution using a string map.

```titrate
import tt::lang::Template;
```

## API

| Signature | Description |
|---|---|
| `substitute(template: string, values: HashMap<string, string>): string` | Replace `${name}` occurrences with mapped values. |

## Example

```titrate
let values: HashMap<string, string> = new HashMap<string, string>();
values.put("name", "Ada");
values.put("age", "36");

let out: string = substitute("Hi ${name}, age ${age}, ${missing} stays", values);
io::println(out);  // Hi Ada, age 36, ${missing} stays
```

## Notes

- Unknown placeholders are left unchanged, as are unterminated `${...` sequences.
- Substitution is single-pass: a value that itself contains `${...}` is not expanded again.
- There is no escaping mechanism for a literal `${`.
