# IPv4 sockets and duplex TCP

[Library](../../stdlib/README.md) · [TCP](../../stdlib/src/net/tcp/socket.crb) · [UDP](../../stdlib/src/net/udp/socket.crb)

Use `std::net::ipv4::from_parts` to build a numeric endpoint. The loopback
clients bind `127.0.0.1` on port zero and connect to the assigned port
from `server.addr()`. A [Listener](../../stdlib/tests/tcp.crb) accepts a
`Connection`. Each socket owner closes its own descriptor on destruction,
including on early exits.

## One connection, two pending operations

The following example uses `std::net::asyn::tcp::Connection`. The blocking
[connection](../../stdlib/tests/tcp_split.crb) supports the same split and
returns each I/O result directly.

```corbo
{
    let (reader, writer) = stream.split();
    let incoming = reader.read(input.data);
    let outgoing = writer.write(output.data);
    let sent = outgoing.await?;
    let received = incoming.await?;
}
```

This fragment assumes distinct initialized byte buffers and a peer that
replies. Each `.await` consumes one Future inside an async body. A short transfer is legal. Check the
counts before consuming the buffers. The [async loopback client](../../stdlib/tests/async_tcp_split.crb)
drives the peer between waits and then reuses the whole stream.

`Connection.split` returns disjoint acquisitions of its two private fields.
Only the connection owns the OS socket. Ending both halves restores access.
[Splitting twice](../../stdlib/tests/negative/tcp_split_overlap.crb) and
[retaining a half](../../stdlib/tests/negative/tcp_split_retain.crb) fail
ownership validation. The [close trace](../../stdlib/tests/socket_cleanup.py)
checks actual descriptor acquisition and release.

## Choosing an API

- Use `std::net::tcp` for blocking operations and
  [`std::net::asyn::tcp`](../../stdlib/src/net/asyn/tcp/socket.crb) for Futures.
  Use `std::net::udp` or `std::net::asyn::udp` for datagrams.
- A [UDP listener](../../stdlib/tests/udp.crb) accepts datagrams with sender
  information. A connected UDP socket uses its configured peer. Handle zero
  bytes and truncation as datagram outcomes.
- See [HTTP framing](HTTP.md) for parsing messages and [TLS](CRYPTO.md)
  for authenticated connections.
