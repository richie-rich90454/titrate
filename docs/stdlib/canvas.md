# Canvas

A pure-Titrate wrapper over the host pixel-buffer primitives. The host owns only pixel storage; colour packing, bounds policy (expressed as boolean results), and buffer lifetime live here. Pixels are addressed by `(x, y)` with an `int` colour value.

```titrate
import tt::graphics::Canvas;
import tt::graphics::Color;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(width: int, height: int)` | Allocate a host buffer. |
| `isValid` | `isValid(): bool` | True when the host allocated the buffer. |
| `getWidth` | `getWidth(): int` | Buffer width. |
| `getHeight` | `getHeight(): int` | Buffer height. |
| `setPixel` | `setPixel(x: int, y: int, color: int): bool` | Write a pixel; false when out of bounds. |
| `getPixel` | `getPixel(x: int, y: int): int` | Read a pixel. |
| `clear` | `clear(color: int): bool` | Fill the buffer with a colour. |
| `destroy` | `destroy(): bool` | Release the host buffer. |

## Example

```titrate
let c: Canvas = new Canvas(8, 8);
let color: int = Color.rgba(10, 20, 30, 255);

c.setPixel(2, 3, color);
io::println(Integer.toString(c.getPixel(2, 3))); // packed colour
io::println(Boolean.toString(c.setPixel(8, 3, color))); // false: out of bounds

c.clear(Color.rgb(0, 0, 0));
c.destroy();
io::println(Boolean.toString(c.isValid())); // false
```

## Notes

- `setPixel`/`clear`/`destroy` return a boolean success flag instead of throwing.
- After `destroy()`, the handle is zeroed and `isValid()` is false.
- `getPixel` on out-of-bounds coordinates depends on the host primitive.
- Requires the graphics host primitives to be available at runtime.
