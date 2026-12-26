# Stage 113 — Blocking IPv4 streams and datagrams

[std::net::tcp](../../stdlib/src/net/tcp/socket.crb) and
[std::net::udp](../../stdlib/src/net/udp/socket.crb) use the ordinary
[platform socket](../../stdlib/src/sys/net/socket.crb) owner. The compiler
and native runtime are unchanged.

## Construction and failure

In the original candidate, extracting a resource with plain `?` and then
returning it inside another owner failed placement (STD-014). A separate
failure occurred when an already constructed platform owner and a failed
bind competed for result storage. See STD-058.

Each bind, connect or accept uses a local SocketSetup. The following
sequence also applies to failed socket creation.

1. Acquire a platform startup count. A failed startup has nothing to release.
2. On open failure, release only the startup count. For accept the platform
   function acquires its own count and balances it on failure.
3. Configure the descriptor. Perform bind and listen, or connect, as requested.
   A failed step releases the descriptor and startup count through
   `release_socket`. Record the original status before cleanup.
4. Only successful setup constructs a PlatformSocket. Its clean method now
   owns the release. On subsequent endpoint failure the local owner is
   finalized normally. A successful wrapper retains it in a definitive field.
5. The public operation returns a typed Result. The internal Option carries
   the fresh success value. The failed branch of `?.return` translates the
   immediately preceding status through the existing socket_error function.
   No match binding is retained. The wrapper never sees a descriptor number.

The same setup functions serve the existing lower-level API. A TCP listener
reads its optional backlog, using 2147483647 on None. An accepted connection
has an independent lifetime. Endpoint getters rebuild a numeric SocketAddr
from its stored IP and port. The selected port is available after binding
port zero.

## Transfers and tests

TCP read and write operate on initialized byte ranges and report the
actual count. The caller handles short transfers. A scoped BufReader or
BufWriter can temporarily own the connection through a Handle. Flush the
writer before dropping it. The buffered_tcp client uses the streams in
the opposite direction after both adapters have ended.

UDP preserves message boundaries, including empty datagrams. The listener
returns sender metadata for replies. A too-small destination consumes the
datagram and reports DatagramTooLarge. The maximum IPv4 payload is 65507
bytes. The connected receiver returns only the transferred count.

Run the clients with loopback access. All addresses are local and the OS
selects the initial ports.

```sh
python3 stdlib/tests/run.py --compiler target/release/corboc-rs --cpu native \
    sockets platform_error tcp udp socket_errors buffered_tcp reactor
```

The low-level platform_error test exercises duplicate bind. The public
socket_errors client checks duplicate TCP and UDP binds, connection refusal
after the TCP listener exits, and rebinding both released ports. The client
uses separate ephemeral ports for the two protocols. These tests establish
observable port release. Native execution on macOS, checking Windows targets
and emitting Linux C++ are separate verification boundaries.

## Exactly-once closure and TLS records

`python3 stdlib/tests/socket_cleanup.py` runs an additional POSIX trace in a
temporary copy of std. It inserts diagnostics at the successful native open
and accept sites and records the result of each actual close. The checker
tracks currently live descriptor numbers, allowing reuse after close. A
double close, missing close, syscall failure or skipped acquisition fails.
On macOS this verified three acquisitions in tcp, two in udp and seven
in socket_errors. The ordinary clients above run the unmodified library.

The [TLS record client](../../stdlib/tests/tls_tcp.crb) specializes the
existing generic record operations for Connection and SocketError. A writer
sends an authenticated close notification. The reader verifies it using
a separate input buffer and the writer rejects a second close. These are
fixed test keys. No certificate, handshake or peer identity is inferred.

## Application traffic after key establishment

[Session](../../stdlib/src/net/tls/session.crb) owns independent receiving and
sending ciphers. The private application_session function takes a 32-byte
master secret and 32-byte transcript hash. It derives both application
secrets, the AES key and IV for each direction. The server reads with the
client secret and writes with the server secret. The client reverses them.
Construction is private. No public handshake entry point issues a Session
yet. The application session alone establishes no peer identity.

Each operation temporarily acquires a TCP connection and bounded buffers.
The caller supplies the same connection throughout. read_one finishes one
record and its temporary acquisitions before the next iteration. An empty
application record resumes the loop. A nonempty one returns its byte count.
Only an authenticated close notification returns zero. An unexpected
content type gives Protocol and a failed record operation gives Transport.
shutdown uses the existing record writer's close notification.

The internal session_tcp fixture uses known test inputs for both endpoints.
It rejects a short master secret, exchanges bytes in both directions,
skips an empty application record and checks shutdown. The negative
session_private client checks that another module cannot call the constructor.
These tests do not establish a certificate chain or negotiate keys.

```sh
python3 stdlib/tests/run.py --compiler target/release/corboc-rs --cpu native \
    tls_tcp session_tcp
```

On Linux ARM64 the ordinary tcp, udp, socket_errors, platform_error,
buffered_tcp, sockets and reactor clients also passed in a container
with loopback only. The TLS clients ran on macOS.
