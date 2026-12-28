# HTTP/1 message streams

[Request and response constructors](../../stdlib/src/net/http/message.crb) · [Headers and body](../../stdlib/src/net/http/stream.crb)

Pass a scoped stream handle to `std::net::http::request` or `response`.
The source supplies `read(self, buffer: [u8]) Result<usize,E>`. The outer
Result handles parsing and transport failures. The inner Option distinguishes
a message from clean end of input.

| Outcome | Meaning |
| --- | --- |
| `Ok(Some(message))` | The message holds access to the stream. Consume the body before parsing the next head. |
| `Ok(None)` | The stream ended before a new message began. |
| `Err(error)` | Inspect the parse or transport failure. A partial head is an error. |

Access `method()`, `target()`, `reason()` and header names and values as
bounded bytes. A field acquisition keeps the underlying storage occupied
until restitution. `body()` selects the body reader when a body exists.

The [framing limits](../../stdlib/src/net/http/body.crb) include an 8,192-byte
request-line budget, an 8,192-byte header-line budget, a 32,768-byte header
budget and at most 100 header fields. See the [limits client](../../stdlib/tests/http_limits.crb),
[fixed-length body](../../stdlib/tests/http_fixed.crb), [chunked body](../../stdlib/tests/http_chunk.crb)
and [outcome handling](../../stdlib/tests/http_outcomes.crb).
