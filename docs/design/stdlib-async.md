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

## Historical scope-bound proposal

[Mutex over an existing value](../../specs/STORAGE.md#mutex-over-an-existing-value)
supersedes the following proposal. See the [verification report](../cycles/STDLIB_62558B6.md)
for the current integer implementations.

The earlier generic mutex contract replaced
the integer API's same-type clone with `share()` returning `SharedMutex<T>`.
The original scope limits every share. The atomic count keeps one protected
value alive if the original descriptor ends first. The ordinary datastack
holds the resource for that scope. A worker's independent frame
cannot prolong a nested mutex's lifetime.

The [generated entry point](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/backend/cpp.rs) currently checks
for pending workers after the Corbo entry body returns. The implementation
must preserve live outermost mutex reservations through local cleanup and
the process termination check. Embedded execution must establish release
before reclaiming storage because the host process continues.
