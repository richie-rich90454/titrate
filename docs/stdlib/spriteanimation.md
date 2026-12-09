# spriteanimation

The `tt.graphics.SpriteAnimation` module provides `SpriteAnimation`, deterministic frame-timing state for a sprite sheet. It advances frames but draws nothing.

```titrate
import tt::graphics::SpriteAnimation;
```

## API

| Signature | Description |
|---|---|
| `fn init(frameWidth: int, frameHeight: int, columns: int, frameCount: int, frameDuration: int, loop: bool)` | Create an animation; `columns` and `frameDuration` are clamped to at least 1. |
| `reset(): void` | Return to frame 0 with zero elapsed ticks. |
| `isFinished(): bool` | True on the last frame when not looping; always false while looping or with no frames. |
| `advance(ticks: int): void` | Advance by `ticks` time units, moving one frame per `frameDuration`. |
| `frameX(): int` | Source-sheet x pixel of the current frame. |
| `frameY(): int` | Source-sheet y pixel of the current frame. |
| `progress(): double` | Current frame divided by total frames (`0.0` when there are none). |

Fields: `frameWidth`, `frameHeight`, `columns`, `frameCount`, `frameDuration`, `loop`, `currentFrame`, `elapsed`.

## Example

```titrate
let anim: SpriteAnimation = new SpriteAnimation(8, 16, 2, 4, 2, false);
anim.advance(1);
io::println(Integer.toString(anim.currentFrame));  // 0
anim.advance(1);
io::println(Integer.toString(anim.currentFrame));  // 1
anim.advance(2);
io::println(Integer.toString(anim.frameX()));      // 0
io::println(Integer.toString(anim.frameY()));      // 16
```

## Notes

- Without looping, `advance` stops on the last frame and `isFinished` becomes true.
- Grid coordinates assume frames are laid out left-to-right, top-to-bottom in `columns` columns.
