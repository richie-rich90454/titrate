# Camera2D

A 2D camera providing world/screen coordinate transforms, zoom, clamping, and viewport culling. The transform math is pure Titrate and needs no host render calls; `centerOnCanvas` reads the viewport size from a `Canvas`.

```titrate
import tt::graphics::Camera2D;
import tt::graphics::Canvas;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(width: int, height: int)` | Create centred at the origin with zoom 1. |
| `setPosition` | `setPosition(x: double, y: double): void` | Move the camera centre. |
| `move` | `move(dx: double, dy: double): void` | Translate by a delta. |
| `setZoom` | `setZoom(value: double): void` | Set zoom; non-positive values are ignored. |
| `worldToScreenX` | `worldToScreenX(worldX: double): double` | World to screen X. |
| `worldToScreenY` | `worldToScreenY(worldY: double): double` | World to screen Y. |
| `screenToWorldX` | `screenToWorldX(screenX: double): double` | Screen to world X. |
| `screenToWorldY` | `screenToWorldY(screenY: double): double` | Screen to world Y. |
| `clamp` | `clamp(minX: double, minY: double, maxX: double, maxY: double): void` | Constrain the camera centre. |
| `isVisible` | `isVisible(worldX: double, worldY: double, width: double, height: double): bool` | Viewport intersection test. |
| `centerOnCanvas` | `centerOnCanvas(canvas: Canvas): void` | Adopt the canvas dimensions. |

## Example

```titrate
let camera: Camera2D = new Camera2D(100, 80);
// world origin maps to the viewport centre
io::println(Double.toString(camera.worldToScreenX(0.0))); // 50.0

camera.setPosition(10.0, -5.0);
camera.setZoom(2.0);
io::println(Double.toString(camera.worldToScreenX(12.0))); // 54.0

io::println(Boolean.toString(camera.isVisible(12.0, -6.0, 1.0, 1.0))); // true
```

## Notes

- `setZoom` ignores values <= 0.
- `clamp` only constrains the camera centre, not the zoom.
- `isVisible` treats the world rectangle's top-left corner and size against the viewport.
- Public fields: `x`, `y`, `zoom`, `viewWidth`, `viewHeight`.
