# BusinessCalendar

Business-day arithmetic with weekend and holiday awareness.

```titrate
import tt::time::BusinessCalendar;
```

## API

| Signature | Description |
|---|---|
| `BusinessCalendar.init(regionCode: string)` | Load holidays for a region from the data file. |
| `isBusinessDay(date: string): bool` | True if `YYYY-MM-DD` is neither a weekend nor a holiday. |
| `businessDaysBetween(start: string, end: string): int` | Count business days in `[start, end)`. |
| `addBusinessDays(date: string, days: int): string` | Move forward (or backward for negative `days`) over business days. |
| `nextBusinessDay(date: string): string` | `addBusinessDays(date, 1)`. |
| `previousBusinessDay(date: string): string` | `addBusinessDays(date, -1)`. |
| `addHoliday(date: string): void` | Register a custom holiday. |
| `removeHoliday(date: string): void` | Remove a holiday. |

The fields `holidays` (`ArrayList<string>`) and `weekendDays` (`ArrayList<int>`) are public.

## Example

```titrate
import tt::time::BusinessCalendar;

let cal: BusinessCalendar = new BusinessCalendar("US");
io::println(Boolean.toString(cal.isBusinessDay("2024-01-02")));  // true
io::println(cal.nextBusinessDay("2024-01-05"));
cal.addHoliday("2024-01-03");
io::println(Boolean.toString(cal.isBusinessDay("2024-01-03")));  // false
```

## Notes

- Dates are `"YYYY-MM-DD"` strings, parsed with `DateTime.fromISO`.
- Weekends default to Saturday and Sunday (day-of-week 5 and 6, Monday = 0); edit `weekendDays` to change them.
- Holidays load from `datetime/holidays.json` under `regionCode`; an unknown region simply has none.
- `businessDaysBetween` includes the start date and excludes the end date.
- `addBusinessDays` accepts negative counts; the `next`/`previous` helpers are shortcuts.
