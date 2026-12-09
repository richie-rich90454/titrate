# shadersource

The `tt.graphics.ShaderSource` module provides `ShaderSource`, which assembles GLSL source line by line and validates the resulting text before handing it to the host compiler.

```titrate
import tt::graphics::ShaderSource;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty shader builder. |
| `add(line: string): void` | Append a raw source line. |
| `addDefine(name: string, value: string): void` | Append `#define name value`. |
| `lineCount(): int` | Number of buffered lines. |
| `reset(): void` | Clear all lines. |
| `build(): string` | Join the lines with newlines. |
| `countChar(source: string, target: string): int` | Count occurrences of a one-character `target` in `source`. |
| `bracesBalanced(source: string): bool` | True when `{` and `}` counts match. |
| `hasMain(source: string): bool` | True when `source` contains `void main`. |
| `validate(source: string): bool` | True when non-empty, has a main, and braces balance. |

Field `lines` is public.

## Example

```titrate
let shader: ShaderSource = new ShaderSource();
shader.addDefine("MAX_LIGHTS", "8");
shader.add("void main() {");
shader.add("  gl_Position = vec4(0.0);");
shader.add("}");

let src: string = shader.build();
io::println(Integer.toString(shader.lineCount()));   // 4
io::println(Boolean.toString(shader.validate(src))); // true
io::println(Boolean.toString(shader.bracesBalanced("void main() {"))); // false
```

## Notes

- Validation is textual: it checks for `void main`, non-empty source, and equal brace counts. It does not parse GLSL or check brace nesting order.
- `countChar` compares each character against `target`; pass a single-character string.
