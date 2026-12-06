# AABB

An axis-aligned bounding box in 3D, defined by minimum and maximum corners.

```titrate
import tt::math::geometry3d::AABB;
```

## API

| Signature | Description |
|---|---|
| `fn init(min: Vec3, max: Vec3)` | Build a box from its minimum and maximum corners. |
| `center(): Vec3` | Midpoint of the box. |
| `size(): Vec3` | Extent along each axis (`max - min`). |
| `contains(point: Vec3): bool` | True if the point lies inside or on the box. |
| `containsAABB(other: AABB): bool` | True if `other` is fully inside this box. |
| `intersects(other: AABB): bool` | True if the two boxes overlap or touch. |
| `merge(other: AABB): AABB` | New box covering both boxes. |
| `expand(point: Vec3): AABB` | New box grown to include the point. |
| `surfaceArea(): double` | Total surface area. |
| `volume(): double` | Enclosed volume. |
| `equals(other: AABB): bool` | Corner-wise equality. |
| `toString(): string` | `"AABB(min, max)"`. |

The fields `min` and `max` are public `Vec3` values.

## Example

```titrate
import tt::math::geometry3d::AABB;
import tt::math::vec::Vec3;

let box: AABB = new AABB(new Vec3(0.0, 0.0, 0.0), new Vec3(2.0, 2.0, 2.0));
io::println(Double.toString(box.volume()));                              // 8
io::println(Boolean.toString(box.contains(new Vec3(1.0, 1.0, 1.0))));    // true
let grown: AABB = box.expand(new Vec3(3.0, 0.0, 0.0));
io::println(Double.toString(grown.size().x));                            // 3
io::println(Boolean.toString(box.intersects(grown)));                    // true
```

## Notes

- `contains` and `intersects` include the boundary.
- `merge` and `expand` return new boxes; they do not mutate the receiver.
- No validation is done on corners: `min` is assumed to be component-wise less than or equal to `max`.
