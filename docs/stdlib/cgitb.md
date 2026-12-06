# Cgitb

A CGI traceback handler for Python `cgitb` parity. It formats an exception as a rich HTML page or plain text, optionally writes the report to disk, and optionally prints it to stdout. A global `Hook` can be installed and reused.

```titrate
import tt::net::Cgitb;
import tt::lang::Traceback;
import tt::util::ArrayList;
```

## API

| Function / Method | Signature | Description |
|---|---|---|
| `enable` | `enable(display: bool, logdir: string, context: int, format: string): Hook` | Install a global hook. |
| `enableDefault` | `enableDefault(): Hook` | Enable with display=true, no logdir, HTML. |
| `handle` | `handle(info: ExceptionInfo): string` | Handle using the installed hook or a default. |
| `reset` | `reset(): void` | Uninstall the global hook. |
| `getHook` | `getHook(): Hook` | Currently installed hook, or null. |
| `makeInfo` | `makeInfo(etype: string, evalue: string, frames: ArrayList<Traceback.Frame>): ExceptionInfo` | Build exception info. |
| `Hook.configure` | `configure(display: bool, logdir: string, context: int, format: string): void` | Configure a hook. |
| `Hook.handle` | `handle(info: ExceptionInfo): string` | Format, log, and optionally print. |
| `Hook.formatHtml` | `formatHtml(info: ExceptionInfo): string` | HTML report. |
| `Hook.formatText` | `formatText(info: ExceptionInfo): string` | Plain-text report. |
| `Hook.logToFile` | `logToFile(info: ExceptionInfo, output: string): void` | Write the report into `logdir`. |

## Example

```titrate
let frames: ArrayList<Traceback.Frame> = new ArrayList<Traceback.Frame>();
let info: ExceptionInfo = makeInfo("ValueError", "bad input", frames);

let hook: Hook = enable(false, "", 5, "text");
let report: string = handle(info);
io::println(report);

reset();
io::println(Boolean.toString(getHook() == null)); // true
```

## Notes

- `format` selects `"html"` (default) or anything else for text.
- Log filenames use a pseudo-random timestamp, so they are not strictly unique.
- `context` is stored but not used when rendering frames.
- Without an installed hook, `handle` creates a default `Hook` for that call.
