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

## Synchronization boundary

Both families pair a scoped `MutexState<T>` with cloneable `Mutex<T>`
descriptors and a scoped `MutexGuard<T>`. The state acquires the existing
`send` value and owns one inline native lock. The guard exposes the original
through `deref()`. Guard cleanup releases the lock after derived accesses end.

Blocking guards are `!send` because the locking thread must unlock the OS
mutex. The async family queues a waiter in the suspended future. It holds a
native mutex only during short queue operations. Grant or cancellation hands
off to the next waiter. A guard may resume on a different worker.

See [the storage contract](../../specs/STORAGE.md#mutex-over-an-existing-value),
[implementation](../stages/130-generic-mutex.md) and [usage](../../stdlib/README.md#choosing-blocking-or-asynchronous-operations).
