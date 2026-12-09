# Backtest

Event-driven backtesting engine with position, PnL and equity tracking.

```titrate
import tt::hft::Backtest;
```

## API

| Signature | Description |
|---|---|
| `BarData.init(o: double, h: double, l: double, c: double, v: double, t: double)` | OHLCV bar record. |
| `BacktestResult.init()` | Empty result record. |
| `BacktestEngine.init(capital: double, comm: double, slip: double)` | Create an engine with starting capital, commission and slippage. |
| `buy(price: double, qty: double): void` | Fill a buy at `price + slippage`, charging commission. |
| `sell(price: double, qty: double): void` | Fill a sell at `price - slippage`, charging commission. |
| `updateEquity(currentPrice: double): void` | Snapshot equity and append a return. |
| `getResult(): BacktestResult` | Roll up return, drawdown, Sharpe, trades and win rate. |
| `sharpeRatio(): double` | Annualized Sharpe ratio from recorded returns. |

## Example

```titrate
import tt::hft::Backtest;

let engine: BacktestEngine = new BacktestEngine(10000.0, 1.0, 0.5);
engine.buy(100.0, 10.0);
engine.updateEquity(101.0);
engine.sell(101.0, 10.0);
engine.updateEquity(101.0);

let result: BacktestResult = engine.getResult();
io::println(Double.toString(result.totalReturn));
io::println(Integer.toString(result.totalTrades));   // 2
```

## Notes

- `buy` fills at `price + slippage`; `sell` fills at `price - slippage`; both charge commission.
- `position` may go negative (short); `entryPrice` is overwritten by each buy.
- A sell counts as a win when `(fill - entryPrice) * qty > 0`.
- Sharpe is annualized with `sqrt(252)`; max drawdown is measured from the running equity peak.
- `BarData` is a plain record; the engine does not consume it.
