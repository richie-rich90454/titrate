# uribuilder

The `tt.net.UriBuilder` module provides `UriBuilder`, a fluent assembler for scheme, host, port, path, query, and fragment.

```titrate
import tt::net::UriBuilder;
```

## API

| Signature | Description |
|---|---|
| `fn init(scheme: string)` | Start a URI with a scheme (possibly empty). |
| `setHost(host: string): UriBuilder` | Set the host and return `this`. |
| `setPort(port: int): UriBuilder` | Set the port (-1 means none) and return `this`. |
| `setPath(path: string): UriBuilder` | Set the path and return `this`. |
| `setQuery(query: string): UriBuilder` | Set the query, with or without a leading `?`. |
| `setFragment(fragment: string): UriBuilder` | Set the fragment, with or without a leading `#`. |
| `isValid(): bool` | True when the scheme is well-formed and the port is in -1..65535. |
| `build(): string` | Assemble the URI, or `""` when invalid. |
| `toString(): string` | Alias for `build()`. |
| `buildUri(scheme: string, host: string, port: int, path: string, query: string): string` | Assemble a URI from parts in one call. |

Fields `scheme`, `host`, `port`, `path`, `query`, and `fragment` are public.

## Example

```titrate
let b: UriBuilder = new UriBuilder("https");
b.setHost("example.com");
b.setPort(8443);
b.setPath("a/b");
b.setQuery("q=1");
b.setFragment("top");
io::println(b.build());  // https://example.com:8443/a/b?q=1#top

io::println(buildUri("http", "example.org", 80, "/p", "x=2"));
// http://example.org:80/p?x=2
```

## Notes

- A scheme must start with a letter and contain only letters, digits, `+`, `-`, or `.`.
- Ports outside -1..65535 make the builder invalid, and `build` then returns `""`.
- IPv6 hosts containing `:` are bracketed automatically.
- A path without a leading `/` gets one added; leading `?` and `#` on query and fragment are stripped.
