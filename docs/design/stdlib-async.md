# Blocking and asynchronous standard library APIs

**Approved convention.** The import selects the execution model. Put
blocking types in their ordinary module and asynchronous types under
`asyn` with the same names. The two public types are distinct. They may
share the implementation that manages the underlying resource.

| Blocking | Asynchronous |
| --- | --- |
| `std::io::File` | `std::io::asyn::File` |
| `std::io::buffered::{BufReader, BufWriter}` | `std::io::asyn::buffered::{BufReader, BufWriter}` |
| `std::net::tcp::{Listener, Connection, ReadHalf, WriteHalf}` | `std::net::asyn::tcp::{Listener, Connection, ReadHalf, WriteHalf}` |
| `std::net::udp::{Listener, Connection}` | `std::net::asyn::udp::{Listener, Connection}` |
| `std::sync::Mutex` | `std::sync::asyn::Mutex` |
| `std::sync::channel::Channel` | `std::sync::asyn::channel::Channel` |
| `std::sys::net::PlatformSocket` | `std::sys::net::asyn::PlatformSocket` |
| `std::time::Timer` | `std::time::asyn::Timer` |

Keep operation names stable. For example, a blocking caller writes
`mutex.lock()` and an async caller writes `mutex.lock().await`. Operations
that inspect local state or create another endpoint can remain synchronous.
The async API keeps the owner acquired through completion or cancellation.
Mutex clones share the same synchronization resource. Each guard
holds exclusive access, with restitution before unlock.

Expose safe constructors publicly. Reserve raw descriptor installation,
guard creation and verified results for operations that establish their
invariants. A fallible acquisition such as opening a file still returns
a Result. The compiler checks ordinary visibility and ownership contracts.

## Current synchronization boundary

The native [gate](../../stdlib/native/runtime/include/corbo/sync.hpp) stores
an integer. Each `mutex.clone()` and successful lock acquisition keeps the
gate alive. The last mutex or guard releases it. Cloning does not require
a `clone` method on the protected value. Guard cleanup releases the
acquisition before releasing its share of the gate.

Both imports use `pub struct MutexGuard: scope`. The explicit marker makes
the guard's scope limit part of its declaration, independent of how it
stores the protected value. The blocking `lock(self) scope MutexGuard<T>`
constructs a fresh guard for its caller. A local guard keeps that limit
when moved into another holder. A helper cannot extend the limit by
returning that local, even with its own `scope` result marker.

The async helper and `lock()` forward the result directly. The block
receiving `mutex.lock().await` limits the guard. Use `std::sync::Mutex` for blocking access.
The mutex must outlive the guard. See [Stage 116](../stages/116-caller-scope.md).

## Historical scope-bound proposal

[Mutex over an existing value](../../specs/STORAGE.md#mutex-over-an-existing-value)
supersedes the previous proposal to use a separate SharedMutex type. Follow
the specification for the intended design and the [library guide](../../stdlib/README.md)
for the current integer implementations.
