# XmlXPathLite

`XmlXPathLite` is a minimal path query over `XmlNode` trees. It supports `/a/b[0]` style paths: direct-child matching by tag with an optional 0-based index applied per parent. No native calls.

```titrate
import tt::xml::XmlXPathLite;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `XmlXPathLite.select` | `select(root: XmlNode, path: string): ArrayList<XmlNode>` | Every node matching the path; empty list for an empty, malformed, or non-matching path |
| `XmlXPathLite.selectOne` | `selectOne(root: XmlNode, path: string): XmlNode` | First matching node, or `null` when nothing matches |

## Example

```titrate
let root: XmlNode = new XmlNode("root");
let a: XmlNode = new XmlNode("a");
let b: XmlNode = new XmlNode("b");
a.addChild(b);
root.addChild(a);

let q: XmlXPathLite = new XmlXPathLite();
let hits: ArrayList<XmlNode> = q.select(root, "/root/a/b[0]"); // one node
let first: XmlNode = q.selectOne(root, "/root/a/b");            // b
let missing: XmlNode = q.selectOne(root, "/root/nope");         // null
```

## Notes

- Only direct-child steps joined by `/` are supported. No `//`, `*`, attributes, or predicates other than `[n]`.
- The leading segment names the root element itself, not one of its children.
- Without an index (`b`) every matching child is returned; with an index only that position per parent is kept.
- Indices are 0-based and out-of-range indices yield nothing.
