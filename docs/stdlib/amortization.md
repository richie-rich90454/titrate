# Amortization

Fixed-rate, equal-payment loan amortization with a per-period schedule.

```titrate
import tt::finance::Amortization;
```

## API

| Signature | Description |
|---|---|
| `AmortizationRow.init(period: int, payment: double, principal: double, interest: double, balance: double)` | One payment row. |
| `AmortizationResult.init(schedule: ArrayList<AmortizationRow>, periodicPayment: double, totalPayment: double, totalInterest: double, periods: int)` | Schedule plus rolled-up totals. |
| `AmortizationResult.lastBalance(): double` | Balance after the final period (0.0 when the schedule is empty). |
| `amortize(principal: double, annualRate: double, periods: int): AmortizationResult` | Build the full schedule. |

## Example

```titrate
import tt::finance::Amortization;

let r: AmortizationResult = amortize(10000.0, 0.12, 12);
io::println(Double.toString(r.periodicPayment));
io::println(Double.toString(r.totalInterest));
io::println(Double.toString(r.lastBalance()));       // 0
io::println(Integer.toString(r.schedule.size()));    // 12
```

## Notes

- `annualRate` is divided by 12, so `periods` is a number of months.
- A zero rate splits the principal evenly; otherwise the payment is the standard annuity formula.
- `principal <= 0` or `periods <= 0` returns an empty schedule with zero totals.
- The final payment is adjusted so the balance lands on exactly zero despite floating-point residuals.
- O(periods) time and space.
