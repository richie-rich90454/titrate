# XmlValidator

`XmlValidator` checks that an XML string has balanced tags using a stack. It is pure Titrate with no native calls.

```titrate
import tt::xml::XmlValidator;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `XmlValidator.isValid` | `isValid(xml: string): bool` | True when every opening tag has a matching closing tag |

## Example

```titrate
let v: XmlValidator = new XmlValidator();
io::println(Boolean.toString(v.isValid("<a><b></b></a>"))); // true
io::println(Boolean.toString(v.isValid("<a></b>")));        // false
io::println(Boolean.toString(v.isValid("<a/><b />")));      // true
```

## Notes

- Handles self-closing tags (`<a/>`), comments, CDATA, declarations, and processing instructions.
- Only checks tag balance; it does not validate attributes, namespaces, or names.
- Unclosed comments, CDATA, or tags make it return `false`.
- shortcut: a `>` inside a quoted attribute value ends the tag early; upgrade to a real tokenizer if attribute values may contain `>`.
