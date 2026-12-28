# Stage 115 — Standard library migration and review decisions

This stage supersedes the pending entries in Stages 107–114 for the APIs
listed here. The [ledger](../../stdlib/MIGRATION.md) maps the 107 original
files to behavior in the new language. The public surface deliberately
changes where the old code depended on references, hidden native collection
types or relocation. The following decisions are recorded for review.

[Stage 122](122-partial-parameters-and-tcp.md) records the subsequent restore
of explicit partial inputs, TCP split and the extended target matrix. The
measurements below describe the earlier migration run.

## Storage, removal and reuse

1. A storage provider selects the next byte offset. The shared prepare,
   construct and commit sequence publishes the item only after successful
   construction. The backing address and initialized length stay in the
   ordinary descriptor. A scalar literal or scalar variable initializes a
   fresh item. This rule leaves the ordinary argument and return rules intact.
2. A concrete item may contain a sequence of scalars. Ownership summarizes
   the initialized prefix when no external identity needs tracking.
   The planner records the constructor invocation, concrete body, backing
   requirement and capacity in the body plan. At that call the backend
   supplies a fresh bounded child reservation on the prepared slot's stack.
   The outer growth record pairs that child with its parent byte offset.
   Several live items can never share the same child reservation. No word is
   added to each element. Ordinary elements need no entry in this list.
3. The shared sequence mutation `drop_last()` requires a writable,
   unrestricted original prefix. Reject outstanding item acquisitions,
   narrowed ranges and contents requiring individual lifetime evidence.
   The generated operation finalizes the last initialized item in place
   before shrinking the prefix. It returns the new length as `usize`.
   Calling `drop_last()` on an empty sequence is a fatal bounds error.
   Shrink releases the slot's attached regions
   in reverse order, clears retired binding, growth and exported-address
   metadata and decreases occupied bytes. Other slots keep their identities.
   Clearing and destruction apply the same ordering. A whole release also
   removes empty views at the reservation's end.
4. Vector exposes `index(i)` and `drop_last()` as separate operations. The
   caller checks for emptiness and computes the last index before acquiring
   the item. Any temporary acquisition must end before removal. To keep a
   value, the caller can copy a scalar by assignment or explicitly clone an
   object. Removal itself requires neither duplication nor permanent transfer.
   The [cleanup regression](../../stdlib/tests/vector_cleanup.crb) checks
   that a clone remains usable after the original is destroyed. Both are
   cleaned once, followed by items 2, 1 and the newly inserted 4.
5. The general raw `[T].push(value)` still tracks transfers that carry debts.
   It is a different contract from constructing a fresh item directly at a
   provider offset. Unbounded repetition of individually tracked items,
   including scoped receipts, remains outside that prefix representation.

## Collection and text APIs

- `std::collections::Pool<T>` owns a region. `next_slot()` returns a checked
  index or `PoolError::Full` before construction. `insert(args)` delegates to
  the element constructor. Scope and a live acquisition protect the slot.
  [`pool.get(i)`](116-caller-scope.md) returns an exclusive caller-scoped
  `A<T>` through a private constructor. Dropping A restores access. Only
  the pool destroys its items. `clear()` allows reuse of the empty prefix. There is no implicit
  recycling of arbitrary holes or relocation of existing values.
- `std::collections::HashMap<K,V>` uses up to 64 heads and one-based chain
  indices. [Stage 117](117-primitive-extensions.md) replaces the original
  integer and Boolean key list with `eq` and `hash` requirements. Insertion
  retains the key and value. Updating an existing scalar value keeps its
  entry. Scalar lookup returns an independent copy.
- String owns UTF-8 bytes. The read acquisitions from `as_bytes()` and
  `slice(start,end)` use the existing bounded byte representation. Invalid
  endpoints and cuts through an encoding return distinct errors from `slice`.
  [Stage 118](118-narrow.md) adds `String.range` for same-type acquisitions
  with fatal bounds and UTF-8 checks.
  The original fixed array kept text on the stack before regions existed.
  The String descriptor and its separate byte region now both live on the
  datastack. The [native client](../../stdlib/tests/string.crb) checks the
  default capacity, a block override and the capacity of an existing String
  inside that block. The separate per-instance limit and replacement API
  have been removed.
- `text::split` and `text::split_bytes` own snapshots. [String.split](119-string-split.md)
  keeps a scoped handle to the original bytes until the iterator ends.
  Both implementations copy the separator and preserve empty pieces.
- [Stage 120](120-iterator-map.md) infers the output of `map(mapper)`
  and checks an explicit `map<U>(mapper)` against the callback result.
  `map_scoped` takes an explicit Handle to a capturing mapper, so no closure
  debt becomes a temporary struct field. See the [example](../../stdlib/tests/iter_capture.crb).

## Execution and synchronization

The [paired module convention](../design/stdlib-async.md) makes the
execution mode part of the imported type. Async File, Channel, Mutex,
TCP and UDP endpoints own their blocking counterpart. The Windows
`receive_timeout` operation accepts the async PlatformSocket. The typed
endpoint stays acquired until the pending operation completes. Construction
from an existing endpoint transfers that endpoint with `retain`. Reading
local metadata and creating a peer endpoint stay synchronous.

A fallible factory can propagate the original error with `?` and place the
successful payload inside a different returned aggregate. The shared
[placement fallback](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/memory/planner/fallback.rs) checks each exit
where the allocation survives. A child in the outgoing tree must have a
live parent edge into result storage at that exit. Every such exit must
use the caller result at offset zero as its root. The parents may differ
between exits. The original reservation stays attached to the caller
result, preserving its address and cleanup. The backend test
`propagated_error_and_rewrapped_success_keep_the_original_result_alive`
observes both exits and counts cleanup.

Keep application entry synchronous. The [local execution client](../../stdlib/tests/executor.crb)
uses `task(local).join()` to drive a fresh Future on the calling thread.
The [synchronization client](../../stdlib/tests/async_sync.crb) supplies
arguments at Future creation. Both use the typed consuming wait directly.

Member resolution records the concrete Future receiver. Ownership opens
its captures and invokes the saved body through the same operations as
await, without suspending the caller. Generated code calls
`corbo_task_complete`, saves the result binding, then consumes the frame
with `corbo_task_take`. This preserves the caller's result reservation and
restitutes inputs that the result does not carry. Local waits require no
send certification. [Babi](../../stdlib/src/babi/launch.crb) launches named
and anonymous Futures. Each call chooses its provider directly. Launch failure
stops the program. Dropping an unwaited handle waits for completion and
destroys the unused result. See [Stage 121](121-async-execution.md)
for execution, result ownership, thread creation and custom queues.

Blocking std operations arm the next child poll in their own active context.
The runtime dispatches only a fresh send child. The parent stays on its
original executor. Completion and registration share the scheduler lock,
so completion before registration returns ready and later completion wakes
the waiting root. The child keeps its original argument acquisitions.
Dropping a started offload waits for completion before releasing the frame.
This can delay cancellation for a blocking operation. The default runtime
reaps completed worker threads on subsequent launches and joins the rest at
shutdown. A custom scheduler supplies the existing blocking hook.

- File operations, monotonic sleeps, socket I/O and contended synchronization
  use this mechanism. Unix reads use one-shot kqueue or epoll readiness.
  On Windows the socket owns its completion port. A timed receive cancels and
  drains the exact OVERLAPPED operation before its buffer can be restituted.
- `Mutex.clone()` shares a single lock and protected value. Each clone
  and active guard keeps the resource alive. Channel endpoints use
  `Channel.endpoint()` to share the bounded FIFO. Their current payload contract is
  integer types. A mutex guard owns a logical gate until cleanup, including
  across worker changes. No OS mutex is held across polls. Channel close
  wakes waiters, rejects new sends and lets receivers drain queued values.
  A zero capacity returns InvalidCapacity. Users must arrange progress for
  blocking waits, especially with a joined worker.
- Generated startup supplies process arguments to std. `env::args` validates
  UTF-8, range and destination size before writing. Native embedding without
  startup reports unavailability. `runtime::metrics::memory_stats()` samples
  process-wide managed counts independently. Reserved counts virtual
  capacity, committed counts backed pages and occupied counts live fixed
  reservations plus published region bytes. Unused capacity and forbidden
  tails are excluded from occupied. These are not process RSS measurements.

## Certificates and authenticated I/O

The extended suite exercises public signing, verification, key agreement,
private key export and signed chain acceptance. The TLS trust fixture adds a
handshake header, context, entry list and empty extensions around the same
signed leaf. Its harness checks the actual encoded size before slicing input.
The public Certificate API checks the framing again before resolving the key.

Use the explicit `std::net::tls::openssl` provider for authenticated sessions.
It owns the TLS session and a scoped Handle to the TCP stream. It requires
TLS 1.3 or later and checks trust and host identity before publishing the
client. Server setup checks the chain and matching private key. The optional
[toolchain wrapper](../../stdlib/native/openssl-cxx) uses pkg-config.
Negotiation belongs to this provider. The Corbo record, transcript, certificate
and framing modules retain their separate tests. No independent complete
pure-Corbo negotiation or security audit is claimed.

## Platform evidence and repeatability

Run the [commands](../../stdlib/README.md#running-the-migration-tests) from the
repository root. Each module batch uses a real importing program and an
explicit region size. Batches limit unrelated import collisions and stay below
the existing send convergence guard. Emitting an importer does not instantiate
every generic method. Standalone native clients exercise the actual methods.

The Windows ABI uses the 64-bit target check, Winsock before Windows headers,
and import libraries after the object files. MinGW and Wine exercise x86-64
executables including timeout, cancellation and another receive on the same
socket. Wine reported Windows error 50 when asked to reproduce a protected
file DACL. Keep the requested permission check fail-closed. Default file
creation is tested separately. The strict permission clients require native
Windows and a suitable filesystem. Windows ARM64 evidence is C++ emission.

### Verification record

| Check | Result | Boundary |
| --- | ---: | --- |
| macOS arm64 std clients | 155 passed | Distinct clients across the suite and targeted reruns, including all six extended cases. Includes internal fixtures |
| Negative source checks | 13 rejected as expected | Ownership, visibility, read access and scope diagnostics |
| Linux arm64 and x86-64 | 29 passed on each | Offline container runs of the platform subset during migration |
| Windows x86-64 | 10 passed | Corboc build and link with MinGW, executed under Wine |
| Linux and Windows emit-cpp | 78 passed | Both supported architectures, including the Windows cancellation fixture |
| Module inventory | 63 modules per target | 134 applicable source files on each Unix target, 136 on Windows |
| Focused Rust integration | 52 backend, 51 package and 3 runtime passed | Sequences, ranges and async backend selection. Separate storage-provider unit tests passed |
| CMake | 2 passed | Native runtime and C ABI |
| OpenSSL loopback | Passed | Client and server, wrong name and untrusted root |

The Linux runs started before the final worker reaping change. The final
runtime cancellation test and updated clients also ran on macOS. The
Windows compatibility run was split after the host x86 emulator asserted
in signal handling on the TCP client. The retry passed with the same
source. Native Windows and native Windows ARM64 execution were unavailable.

Two previously deferred compiler reproducers remain independent of this
module inventory. The mixed Boolean [condition](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/docs/reproducers/std-freeze/clients/condition.crb)
still exits 1. The nested retained-resource [placement](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/docs/reproducers/std-freeze/clients/placement.crb)
still diagnoses UnresolvedEscape. The installed Base64 decoder separates
the tests and the socket clients construct their owners under the current
contracts. Neither compiler issue is counted as fixed by the migration.
