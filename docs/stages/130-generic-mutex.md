# Generic mutexes and typed locations

Both [blocking](../../stdlib/src/sync/mutex.crb) and
[async](../../stdlib/src/sync/asyn/mutex.crb) APIs start with an existing
value. For example, a non-cloneable `Dispatcher` can be used as follows.

```corbo
let dispatcher = Dispatcher::new();
{
    let state = MutexState<Dispatcher>::new(dispatcher);
    let mutex = state.mutex();
    let peer = mutex.clone();
    let guard = peer.lock();
    guard.increment();
}
// The caller sees the update in the original dispatcher.
```

Import `std::sync::asyn::MutexState` and use `peer.lock().await` in an
async caller. Only locking can create a guard publicly. For a scalar,
write `let number := guard.deref();` and mutate `number`.
The original integer-only constructor and `get` / `set` interface are retired.

## State beside the protected value

The [Table example](../../specs/STORAGE.md#protecting-a-sibling-field)
uses the same mutex API when the dispatcher and state are fields of one
object. A table method and its caller both see the dispatcher as masked.
The guard operates on the original dispatcher. Ending the guard permits
the next lock while direct access remains blocked by the state.
[Stage 116](116-caller-scope.md#direct-field-initialization) describes how
the compiler checks the two field paths and orders cleanup.

The native `scoped_field` fixtures in [packages.rs](../../tests/packages.rs)
exercise a vector, a dispatcher containing a fixed array of slots, a whole
table transfer, two lock operations and a finalizer observing the updates.
An async client keeps the guard across a suspension in a nested holder.

## Compiler inputs and invariants

1. `new(value: send T) from value` uses ordinary structural send checking.
   Stored fields and payloads matter. Cloning the payload is unnecessary.
   `MutexState` masks the input until state cleanup.
2. `state.mutex()` acquires that state. `clone(self: read)` returns a
   descriptor with `inherits self`. [Mask membership](127-inherits.md)
   keeps the state inaccessible through the last peer. A same-type peer
   may outlive its first descriptor only if all exits verify the identical
   external location in the same field. The acquisition limit still applies.
3. The std-only `UnsafeAddress<T>` type uses the bounded native-address
   layout. In `unchecked`, `unsafe_addrof` establishes a location at
   construction. `from` supplies the actual acquisition. Assigning an
   existing location into a new descriptor copies its binding. The guarded
   `Location` field records storage identity separately from a resource
   owed restitution. Each exit must establish origin and type coverage.
   Missing or ambiguous provenance fails validation. Ordinary `Address<T>`
   remains scoped. Neither emits a second payload or ownership counter.
4. A guard constructor reads the typed target only after locking. Its
   receiver limit still applies. `valueof<T>` requires the matching typed
   target. Projection uses the existing owner stack and masks the access
   descriptor while the temporary result is live. A nested use of the
   result cannot unlock the guard. Only restitution to the recorded
   predecessor clears this additional mask.
5. The planner uses ordinary stable placement. Both descriptor families
   cache the native lock address privately for access before a grant. The
   lock and async waiter each use one aligned `[u64; 16]` field. C++ checks
   fit and alignment at compilation, constructs in place and destroys once.
   Only the original owner ultimately finalizes `T`.

## Execution

The blocking guard holds a native mutex and is `!send`. Async acquisition
uses the [native queue](../../stdlib/native/runtime/include/corbo/sync.hpp).
Polling registers one stable waiter under a short lock. Repeated polls
refresh its waker. The next suspension reports `CORBO_PENDING` once,
then the ordinary yield mode resumes. Release grants the oldest waiter
before notifying it outside the lock. Cancellation unlinks a pending
waiter or passes on an unconsumed grant. A consumed grant belongs to the
guard, which unlocks after its derived accesses end.

Cancellation actions from different visits to a suspension carry distinct
step identities. Emission requires coverage at the original action guard
and compatible cleanup bindings on every visit. No runtime owner stack
is generated.

## Diagnostics and verification

Generic conformance still checks synthesized applications. If a failed
application is written directly, E0302 points once to each written use.
E0309 reports a non-send target at the argument instead of also repeating
the same requirement on the specialized callable. Independent errors
remain visible.

- `cargo test --locked --lib location_copy_is_not` checks storage identity
  and nested restitution directly on the evolving ownership state.
- `cargo test --locked --test packages mutex` covers stable addresses across workers,
  clone chains, early descriptor destruction, reuse, exact cleanup, async
  suspension, scope escapes, concurrent projections and non-send rejection.
- `cargo test --locked --test runtime` exercises native waiter transitions,
  cancellation racing with release and lock handoff.
- `cargo test --locked --test diagnostics one_generic_failure_per_written_application`
  distinguishes a repeated synthesized failure from two real source sites.
- [Blocking](../../stdlib/tests/sync.crb) and [async](../../stdlib/tests/async_sync.crb)
  clients observe the original value after the state ends.
