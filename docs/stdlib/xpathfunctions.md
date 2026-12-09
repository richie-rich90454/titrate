# XPathFunctions

Free functions implementing XPath 1.0 helper functions on top of `XmlNode` and `XPathExpression`.

```titrate
import tt::xml::XPathFunctions;
import tt::xml::XmlNode;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `count` | `count(node: XmlNode, path: string): int` | Number of nodes matching a path |
| `position` | `position(): int` | Context position stub (always `1`) |
| `last` | `last(): int` | Context size stub (always `1`) |
| `stringValue` | `stringValue(node: XmlNode): string` | Text value of a node |
| `numberValue` | `numberValue(node: XmlNode): double` | Text parsed as a number |
| `concat` | `concat(args: ArrayList<string>): string` | Concatenate all arguments |
| `contains` | `contains(s1: string, s2: string): bool` | Whether `s1` contains `s2` |
| `startsWith` | `startsWith(s1: string, s2: string): bool` | Whether `s1` starts with `s2` |
| `substring` | `substring(s: string, start: double): string` | XPath substring to end (1-based) |
| `substringLen` | `substringLen(s: string, start: double, length: double): string` | XPath substring with length |
| `stringLength` | `stringLength(s: string): int` | Length of a string |
| `name` | `name(node: XmlNode): string` | Qualified tag name |
| `localName` | `localName(node: XmlNode): string` | Tag name without prefix |
| `not` | `not(b: bool): bool` | Logical negation |
| `sum` | `sum(node: XmlNode, path: string): double` | Sum of numeric values of matched nodes |
| `compile` | `compile(expr: string): XPathExpression` | Compile an expression |
| `selectNodes` | `selectNodes(node: XmlNode, expr: string): ArrayList<XmlNode>` | Select nodes by expression |

## Example

```titrate
let root: XmlNode = Xml.parse("<books><book><price>10</price></book><book><price>5</price></book></books>");

let n: int = XPathFunctions.count(root, "//book");        // 2
let total: double = XPathFunctions.sum(root, "//price");   // 15.0
let sub: string = XPathFunctions.substring("hello", 2.0);  // "ello"
let joined: string = XPathFunctions.concat(args);          // args: ArrayList<string>
```

## Notes

- `position()` and `last()` are context-free and always return `1`.
- `substring`/`substringLen` treat `start` as 1-based, per XPath 1.0, and clamp out-of-range positions.
- `numberValue` and `sum` parse text with `Double.parse`.
- `name`/`localName` return `""` for a `null` node.
