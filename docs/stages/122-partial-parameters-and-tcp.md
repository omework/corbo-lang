# Stage 122 — Explicit partial parameters and disjoint TCP halves

## Two uses of field selection

An explicit partial **input** such as `batch: Batch{bytes}` selects what
the callee can acquire. The parser and AST already describe this input.
[Type analysis](30-type-analysis.md) resolves it and still rejects retained
partials. [Future layout](121-async-execution.md) uses the concrete capture
fields. A pending call can therefore keep the selected Vector unavailable
across a yield while the caller changes a sibling.

A joint **return** contract describes what the result can carry. The
[connection](../../stdlib/src/net/tcp/socket.crb) acquires its receiver
normally and returns two of its fields.

```corbo
pub fn split(self) (ReadHalf, WriteHalf)
    leaves self - (.reader, .writer) {
    return (self.reader, self.writer);
}
```

The pair keeps both source relationships. Its components can then be
acquired independently by a read and a write. Neither half can be retained
or used to outlive the socket. While either half is acquired, an operation
that needs the whole connection fails validation.

## From contract to live bindings

At a call, the signature supplies permitted source groups. An independent
outcome remains possible. For a joint outcome the order of the listed
sources does not specify output order. When the saved result schema gives
a unique one-to-one type match with no competing nested placement, the
validator obtains each source through the ordinary receipt operation and
composes those positions into the aggregate. Each extracted position carries
its own predecessor, guard and restitution obligation through unpack.

If the schema cannot identify a unique destination, resources stay on the
wrapper. Consuming a tuple whose wrapper still carries unresolved debt fails
with `ExistingObligation`. For example, two same-typed sources can appear
in either order. The caller can keep such a result whole. Local validation
of the callable still checks the actual returned source group.

## Execution and release

The blocking Connection owns the PlatformSocket. Its halves read and write
synchronously. The async Connection owns a blocking Connection and exposes
its own pair of async halves. Each pair uses the original descriptor.
Only the PlatformSocket closes it. Async methods offload the native operation
through the existing worker mechanism. The separate input and output
buffers remain acquired until their respective completions. A local
Future is lazy. Both acquisitions can be pending before either `.await`.

For an awaited operation followed by `?`, the error payload may survive the
Future, the first Result wrapper and the calling scope. During deferred
routing the planner follows the previously resolved lifetime root through
attached or projected storage. If it reaches the caller result, that
caller supplies the required storage before creation. The same binding
survives nested waits. No payload relocation or allocation at await is
required.

## Reproduction

```sh
cargo test --locked --offline
cargo build --release --locked --offline
python3 stdlib/tests/run.py --compiler target/release/corboc partial tcp_split async_tcp_split
python3 stdlib/tests/socket_cleanup.py --compiler target/release/corboc
python3 stdlib/tests/inventory.py target/release/corboc --reference ../corbo-lang/stdlib/src
python3 stdlib/tests/targets.py target/release/corboc
```

The [blocking](../../stdlib/tests/tcp_split.crb) and
[async](../../stdlib/tests/async_tcp_split.crb) exchanges check different
bytes in the two directions and uses the restored connection after the
halves end. The negative clients try to split twice and retain a half.
The POSIX trace requires exactly one successful close for each listener,
client and accepted socket. The backend regression
`propagated_payload_survives_nested_future_and_call_scope_exit` exercises
both Result variants without a network dependency. Inventory and target
matrix runs check C++ emission separately from host execution.

## Verification record

- The full Rust run passed 1,984 tests, including 163 backend tests, 61
  package tests, three runtime tests and two documentation tests.
- All 169 default std clients passed on macOS arm64 across the suite and
  targeted reruns. This includes internal fixtures. The runner also checked
  38 negative cases. The certificate client was rerun after fixing the TCP
  constructor. The six extended vectors retain their earlier
  [Stage 115](115-stdlib-completion.md) evidence.
- The POSIX trace counted 3 acquisitions for TCP, 3 for split TCP, 2 for
  UDP and 7 for error paths. Each descriptor closed exactly once.
- The migration ledger matched the paths and digest of all 107 original files.
- Inventory emitted C++ for 64 modules on each of macOS arm64, Linux x86-64
  and Windows x86-64. All 86 concrete client and target combinations emitted
  C++ for Linux and Windows on arm64 and x86-64, including both new clients.
  Native execution in this verification run was on macOS arm64.
