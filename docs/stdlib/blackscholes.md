# BlackScholes

Black-Scholes European option pricing, implied volatility and Greeks.

```titrate
import tt::finance::BlackScholes;
```

## API

| Signature | Description |
|---|---|
| `callPrice(s: double, k: double, t: double, r: double, sigma: double): double` | European call price. |
| `putPrice(s: double, k: double, t: double, r: double, sigma: double): double` | European put price. |
| `impliedVolatility(marketPrice: double, s: double, k: double, t: double, r: double, isCall: bool): double` | Volatility implied by a market price (Newton's method). |
| `delta(s: double, k: double, t: double, r: double, sigma: double, isCall: bool): double` | Delta. |
| `gamma(s: double, k: double, t: double, r: double, sigma: double): double` | Gamma. |
| `theta(s: double, k: double, t: double, r: double, sigma: double, isCall: bool): double` | Theta per day. |
| `vega(s: double, k: double, t: double, r: double, sigma: double): double` | Vega per 1% volatility. |
| `rho(s: double, k: double, t: double, r: double, sigma: double, isCall: bool): double` | Rho per 1% rate. |

## Example

```titrate
import tt::finance::BlackScholes;

let call: double = callPrice(100.0, 100.0, 1.0, 0.05, 0.2);
io::println(Double.toString(call));
io::println(Double.toString(delta(100.0, 100.0, 1.0, 0.05, 0.2, true)));
io::println(Double.toString(vega(100.0, 100.0, 1.0, 0.05, 0.2)));
let iv: double = impliedVolatility(call, 100.0, 100.0, 1.0, 0.05, true);
io::println(Double.toString(iv));   // approximately 0.2
```

## Notes

- `s` is spot, `k` strike, `t` time in years, `r` the risk-free rate and `sigma` volatility.
- `vega` and `rho` are divided by 100 and `theta` by 365, matching the per-1% and per-day conventions.
- For `t <= 0`, prices return intrinsic value, `delta` returns a step, and the other Greeks return 0.
- `impliedVolatility` starts at 0.3, runs at most 100 Newton iterations, and returns the current guess when vega is near zero.
