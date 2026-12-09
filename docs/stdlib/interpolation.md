# interpolation

The `tt.math.interpolation.Interpolation` module provides 1D and 2D interpolation functions plus a natural cubic spline class.

```titrate
import tt::math.interpolation::Interpolation;
```

## API

| Signature | Description |
|---|---|
| `linearInterp(x0: double, y0: double, x1: double, y1: double, x: double): double` | Linear interpolation between two points. |
| `interp(x: double, xp: ArrayList<double>, yp: ArrayList<double>): double` | Piecewise linear interpolation, clamped to the sample range. |
| `lagrangeInterp(x: double, xp: ArrayList<double>, yp: ArrayList<double>): double` | Lagrange polynomial interpolation. |
| `newtonInterp(x: double, xp: ArrayList<double>, yp: ArrayList<double>): double` | Newton divided-differences interpolation. |
| `bilinearInterp(x: double, y: double, xGrid: ArrayList<double>, yGrid: ArrayList<double>, zGrid: ArrayList<ArrayList<double>>): double` | Bilinear interpolation on a 2D grid. |
| `nearestInterp(x: double, y: double, xGrid: ArrayList<double>, yGrid: ArrayList<double>, zGrid: ArrayList<ArrayList<double>>): double` | Nearest-neighbour interpolation on a 2D grid. |
| `CubicSpline.init(xp: ArrayList<double>, yp: ArrayList<double>)` | Build a natural cubic spline through the points. |
| `findInterval(x: double): int` | Index of the interval containing `x`. |
| `eval(x: double): double` | Evaluate the spline at `x`. |
| `evalArray(xs: ArrayList<double>): ArrayList<double>` | Evaluate at many points. |
| `derivative(x: double): double` | First derivative at `x`. |
| `integral(a: double, b: double): double` | Definite integral from `a` to `b`. |

`CubicSpline` exposes fields `xp`, `yp`, `a`, `b`, `c`, `d`.

## Example

```titrate
let xp: ArrayList<double> = new ArrayList<double>();
xp.add(0.0); xp.add(1.0); xp.add(2.0);
let yp: ArrayList<double> = new ArrayList<double>();
yp.add(0.0); yp.add(1.0); yp.add(4.0);

io::println(Double.toString(interp(0.5, xp, yp)));  // 0.5

let spline: CubicSpline = new CubicSpline(xp, yp);
io::println(Double.toString(spline.eval(1.5)));
io::println(Double.toString(spline.derivative(1.0)));
io::println(Double.toString(spline.integral(0.0, 2.0)));
```

## Notes

- `xp` must be sorted ascending and free of duplicate abscissae; nothing enforces this.
- `interp` clamps outside the sample range to the first or last `yp`.
- `CubicSpline` uses natural boundary conditions (second derivative zero at the ends) and needs at least two points.
- `bilinearInterp` expects `zGrid[i][j]` to correspond to `(xGrid[j], yGrid[i])`.
