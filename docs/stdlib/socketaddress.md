# socketaddress

The `tt.net.SocketAddress` module provides `SocketAddress` plus IPv4/IPv6 parsing, formatting, and socket-address display helpers.

```titrate
import tt::net::SocketAddress;
```

## API

| Signature | Description |
|---|---|
| `fn init(host: string, port: int)` | Construct an address. |
| `isIpv6(): bool` | True when the host contains `:`. |
| `toString(): string` | Format, bracketing IPv6 hosts and omitting a negative port. |
| `parseIpv4(s: string): ArrayList<int>` | Parse a dotted quad into four octets; empty means invalid. |
| `formatIpv4(octets: ArrayList<int>): string` | Render four octets, or `""` if the list is not length 4. |
| `parseIpv6(s: string): ArrayList<int>` | Parse into eight 16-bit groups; empty means invalid. |
| `formatIpv6(groups: ArrayList<int>): string` | Render in compressed form, or `""` if not eight groups. |
| `isValidIp(s: string): bool` | True when `s` parses as IPv4 or IPv6. |
| `socketAddressDisplay(host: string, port: int): string` | Format a host and port for display. |
| `parseSocketAddress(input: string): SocketAddress` | Parse `host:port` / `[ipv6]:port`; invalid yields empty host and port -1. |

Fields `host` and `port` are public.

## Example

```titrate
io::println(formatIpv4(parseIpv4("192.168.1.1")));  // 192.168.1.1
io::println(formatIpv6(parseIpv6("2001:db8::1")));  // 2001:db8::1
io::println(socketAddressDisplay("::1", 443));      // [::1]:443
io::println(Boolean.toString(isValidIp("fe80::1"))); // true

let addr: SocketAddress = parseSocketAddress("example.com:80");
io::println(addr.host);  // example.com
```

## Notes

- IPv6 parsing rejects embedded IPv4 forms such as `::ffff:1.2.3.4`; upgrade the parser if you need them.
- IPv4 octets with leading zeros (`01.2.3.4`) are rejected, as are values above 255.
- Invalid parses return empty lists; check `size()` rather than trusting the result.
