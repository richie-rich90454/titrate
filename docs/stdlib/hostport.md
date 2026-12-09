# hostport

The `tt.net.HostPort` module provides `HostPort` and parsing/formatting helpers for `host`, `host:port`, and `[ipv6]:port` text.

```titrate
import tt::net::HostPort;
```

## API

| Signature | Description |
|---|---|
| `fn init(host: string, port: int, valid: bool)` | Construct a parsed result; `port` is -1 when absent. |
| `hasPort(): bool` | True when a non-negative port is set. |
| `toString(): string` | Format, bracketing hosts that contain `:` and omitting a negative port. |
| `parseHostPort(input: string): HostPort` | Parse `host`, `host:port`, or `[ipv6]:port`. |
| `formatHostPort(host: string, port: int): string` | Format a host and port in one call. |

Fields `host`, `port`, and `valid` are public.

## Example

```titrate
let hp: HostPort = parseHostPort("example.com:8080");
io::println(hp.host);   // example.com
io::println(Integer.toString(hp.port));  // 8080

let v6: HostPort = parseHostPort("[::1]:443");
io::println(v6.toString());  // [::1]:443

let bare: HostPort = parseHostPort("localhost");
io::println(Boolean.toString(bare.hasPort()));  // false

let bad: HostPort = parseHostPort("host:99999");
io::println(Boolean.toString(bad.valid));       // false
```

## Notes

- An unbracketed IPv6 literal with a port is rejected; bracket the address, as in `[::1]:80`.
- Ports must be numeric and in 0..65535; an empty, missing, or non-numeric port marks the result invalid.
- Invalid parses return `host = ""`, `port = -1`, `valid = false`.
