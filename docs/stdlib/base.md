# Base

The SI base-unit value types: `Meter`, `MeterSquared`, `Second`, `Kilogram`, `Kelvin`, `Mole`, `Ampere` and `Candela`.

```titrate
import tt::units::Base;
```

## API

| Signature | Description |
|---|---|
| `Meter.init(v: double)` (also `Second`, `Kilogram`, `Kelvin`, `Mole`, `Ampere`, `Candela`) | Wrap a raw value. |
| `MeterSquared.init(v: double)` | Area value. |
| `getValue(): double` / `toDouble(): double` | Raw value (all unit classes). |
| `Meter.plus(o: Meter): Meter` / `minus(o: Meter): Meter` | Add or subtract lengths (also `Second`, `Kilogram`, `Kelvin`, `Mole`, `Ampere`, `Candela`). |
| `Meter.times(d: double): Meter` / `div(d: double): Meter` | Scale a length (also `Second`, `Kilogram`, `Candela`). |
| `Meter.times(o: Meter): MeterSquared` | Length × length = area. |
| `equals(o: Meter): bool` / `compareTo(o: Meter): int` | Equality and ordering (all unit classes). |
| `toString(): string` | Value plus the SI symbol loaded from the data file. |

## Example

```titrate
import tt::units::Base;

let a: Meter = new Meter(2.0);
let b: Meter = new Meter(3.0);
let area: MeterSquared = a.times(b);
io::println(Double.toString(area.getValue()));          // 6
io::println(Double.toString(a.plus(b).getValue()));     // 5
io::println(Integer.toString(a.compareTo(b)));          // -1
io::println(a.toString());                              // 2 m
```

## Notes

- Each type is a thin wrapper around a `double`; unit compatibility is enforced only by the static type system.
- `Meter.times(Meter)` is the only operation that returns a different unit type (`MeterSquared`).
- `Kelvin`, `Mole` and `Ampere` have no `times`/`div` methods.
- Unit symbols come from `units/si_units.json`; missing entries fall back to the quantity name.
