# Corbo — Storage providers

**Status** — Growing sequence providers are implemented through native
execution, as are [independent targets](#independently-destructible-targets).
Ordinary inline single-value and fixed-array providers remain future work. See
[Stage 114](../docs/stages/114-storage-providers.md) for the data flow, tests
and limits on items that require individual lifetime tracking.

## Construction and ownership

A storage provider selects the destination of a new value. The provided
type defines how to initialize that value. The provider definitively owns
the completed item.

| Expression | Destination and owner |
| --- | --- |
| `let point = Point::new(x, y)` | Ordinary construction with implicit placement and a local owner |
| `let points = Vector<Point>::new()` | Ordinary construction of the vector itself |
| `points.new(x, y)` | A destination supplied and owned by `points` |
| `points.push(x, y)` | The same operation through the vector's alias |

The last two forms construct one Point directly at its final address.
There is no intermediate Point to move, copy or restitute. The caller
does not acquire a second owner or receive a raw address. Existing
construction and transfer rules still apply to the constructor arguments.

## Storage target and size

`storage<T>(field)` selects exactly one field. The compiler resolves its
declaration and derives the authorized storage range from the concrete field
layout or the configured region. No size callback is required.

| Target field | Storage for items | Initialization at the end of the provider constructor |
| --- | --- | --- |
| `value: T` | One slot of `T::SIZE` bytes aligned to `T::ALIGN` | One live value |
| `data: [T; N]` | The fixed array's complete inline layout | All N elements initialized |
| `data: [T]` | The backing region's configured byte capacity | Only the initialized prefix is live |

For a single value the destination is the field itself, at byte offset
zero relative to that field. The compiler can supply zero when the provider
omits `offset()`. Array and sequence providers supply their byte offset.
The usual zero-sized identity, alignment and bounds rules still apply.
The marker never creates a vacancy in an initialized field. Later edits
use ordinary access and replacement rules.

The storage target identifies where to construct items. It does not grant
permission to share that storage. Cloning a provider has the semantics of
its own declared contract. In particular, declaring a Vector as a provider
does not make two Vectors share their contents.

## Independently destructible targets

**Implemented through native execution.** An `!auto` target lives
independently of its provider and lexical scopes until explicitly freed.

A live provider proves that its own descriptor exists. It cannot prove that
the original allocation still contains a live value. For example, C++ may
have explicitly freed the target while Corbo still holds the descriptor.
Even reuse of the same address for another value of the same type must
leave the old descriptor unable to acquire it.

### Conditional acquisition rule — provisional, to be challenged

> A provider whose target can be destroyed independently of the provider
> must expose that target exclusively through conditional acquisition.

Such a provider must implement `deref_opt(self) Option<T> from self`.
It cannot offer an unconditional `deref()`, transparent access to members
of `T` or direct checked access to the target field. Operations on the
descriptor itself remain ordinary methods. The rule applies to any provider
with this lifetime relationship, independently of its name or allocator.

- `None` leaves the target untouched and creates no restitution obligation.
- `Some` carries a temporary acquisition of the original value at its
  existing address. The acquisition follows the payload through extraction
  and ends on restitution. The target cannot be freed or reused during
  that interval.
- When access can race with explicit release, the parties must use the
  same mutex from before lookup until restitution. Releasing the mutex
  immediately after checking availability leaves the acquired value exposed.

### Construction with `!auto`

The constructor alias `alias new = !auto new;` encapsulates the policy
inside a single-value `storage<T>(data)` provider implementing the contract
above. `T` must be `send`. The caller uses ordinary constructor syntax.
The selected `T::new` overload initializes the target directly at its final
address. The private field `data: StaticAddress<T>` stores its identity.
For scalar T, the alias copies the scalar into independent storage. A scope
limit inside the target conflicts with this independent lifetime. The
current planner rejects constructors whose result contract can carry
caller storage. See [Stage 132](../docs/stages/132-independent-storage.md).

This policy differs from ordinary inline single-value placement. The scope
memory planner handles the provider descriptor alone. The independent
allocator supplies the target storage. The planner records no reservation,
scope lifetime, destruction or reclamation for that target. Scope exit,
provider destruction and cursor reset leave the target alive. Explicit
release must finalize the target exactly once before reclaiming its storage.
Omitting release leaks the allocation. Normal construction, bounds and
ownership checks still apply.

For example, after a successful acquisition, ending the block restitutes
the value. If the allocator has already released it, the block is skipped.

```corbo
use std::WeakHandler;

let handle = WeakHandler<Item>::new(42);

if let value := *handle {
    value.value += 1;
}
handle.free();
```

### Handing off an independent key

`WeakHandler<T>.into_static()` consumes the handler and returns its
`StaticAddress<T>` inside `unchecked`. The operation transfers the existing
slot and generation to the result. It never copies T, changes its address,
republishes the allocation or runs its finalizer. A live acquisition must
end before the consuming call. The old handler is unavailable afterwards.
The recipient must arrange explicit release through the shared runtime.

### Shared allocator and allocation identity

The [shared runtime](CPP_INTEROP.md#independent-allocation-identities)
manages a heterogeneous pool on the static datastack. Corbo and C++ use
one allocation table across threads. All modules exchanging identities
must link to the same runtime instance. Changing the
active thread's scope datastack does not change where a handle resolves.
Only the runtime allocator manages these individual allocations. Ordinary
storage aliases and the existing [Handle](HANDLE.md) contract are unchanged.

The [WeakHandler](../stdlib/src/weak_handler.crb) descriptor contains
one `StaticAddress<T>`. This is the identity exchanged with C++. Its two
words are immutable in the native API. The type comes from `T`. Neither a
runtime pointer nor a cached payload address is needed.

| Field | Meaning |
| --- | --- |
| `slot` | Direct index into the shared table |
| `generation` | Which allocation of that slot the handle identifies |

Each table entry records occupancy, generation and the allocation's bounded
storage location and size. Different slots may hold different concrete types.
The runtime publishes a live entry only after construction completes.
Reusing a slot requires a new generation. An old identity must never resolve
to a later allocation, even if its address and type are identical.

### Resolution and explicit release

`deref_opt()` asks the shared runtime to resolve the handle's identity.
The unchecked operation `runtime::resolve<T>(self)` reads that descriptor.
It must
check that the slot exists, is occupied and has the expected generation
before exposing the bounded target. Failure yields `None` without reading
target memory. On success, the compiler applies the existing `valueof<T>`
operation to the bounded location and packages the acquisition directly
in `Some`. This preserves even a scalar target's identity for `:=`.

Both Corbo's `handle.free()` and C++'s `corbo::free(handle)` request
explicit release through that same allocator. Release must validate the
same identity, exclude new acquisitions before typed cleanup begins,
and reclaim storage only after cleanup. A stale release must never destroy
a later occupant. Dropping the descriptor does not request release.

### Concurrency and the two allocation states

**Agreed.** Each slot has exactly two allocation states, `Available` and
`Freed`. Construction publishes `Available`. Explicit release invalidates
the entry as `Freed` before cleanup. The allocator may reuse the slot only
after cleanup and reclamation have completed, with a new generation.

Resolution and restitution leave the allocation state unchanged. There is
no acquisition counter, busy state or restitution callback. Synchronizing
table operations protects the allocator's own data. A successful generation
check establishes identity only at lookup time.

Where operations can race, callers serialize access and explicit release
through the same mutex on both sides of the Corbo/C++ boundary. Keep the
mutex held through the last use and restitution of an acquired payload,
including a payload extracted from `Some`. If release wins first, subsequent
resolution of that identity returns `None`. If access wins first, release
must wait for the mutex. Native code that bypasses this convention can
invalidate a live acquisition.

## Provider contract

- `storage<T>(data)` declares the provided type `T` and names the target
  field. The concrete receiver determines `T`,
  so callers write `points.new(x, y)` without repeating a type argument.
- The provider callback `system fn offset(self) usize` returns a **byte
  offset** measured from the start of the selected storage range.
  Only the runtime may call it through compiler-generated construction.
  Explicit calls are forbidden even in `unchecked`.
- Only a storage provider may declare `alias push = new;`. The target must
  be the provider's instance construction operation. The alias takes no
  `pub` modifier, adds no wrapper call and grants no additional visibility.
  It does not rename the provider's own static constructor.
- For a struct, resolve the actual constructor of the specialized `T`.
  Each alias covers the full set of [`new` overloads](CONSTRUCTOR.md#111-repeated-new-declarations).
  For example, when `T` declares `new()` and `new(value: i64)`, the same
  `alias push = new;` accepts both `items.push()` and `items.push(42)`.
  Both spellings check the same visibility, argument count, argument types,
  qualifications, generic constraints and ownership relationships as ordinary
  construction of `T`. The usual initialization checks, including CORE-07,
  apply on every successful exit.

For example, given only `Point::new(x: i64, y: i64)`, `points.push(3, 4)`
is valid and `points.push(3)` is an arity error. Passing an existing Point
does not implicitly move it into a new slot. The constructor would have to
accept that argument under its own contract.

## Execution order

1. Acquire the provider exclusively for the construction operation. Preserve
   ordinary argument evaluation order and check conflicting acquisitions.
2. The runtime calls `offset()` once or uses the implicit single-value
   offset. It adds that byte count to the selected storage base. It uses
   checked arithmetic and verifies that the entire destination is vacant,
   aligned to `T::ALIGN` and inside the authorized bounds. For a growing
   sequence, the destination must start at the initialized prefix's end
   and the provider must have growth authority.
3. Use that destination as the constructor's implicit `self`, or initialize
   a scalar there by copying its value. No code may read an uninitialized
   item as a completed `T`.
4. On successful completion the provider owns one more initialized item.
   For a growing sequence, publish the extended bounds and increment the count
   before ending the provider acquisition. Subsequent access and eventual
   cleanup follow the existing rules for initialized contents.

At most one provider callback is required. The provider computes a number.
The system alone handles addresses and keeps the vacant destination private
until initialization completes. The current constructor model has no
recoverable failure exit. Capacity exhaustion remains fatal. No rollback
protocol for fallible constructors is specified.

## Scalar initialization

For a primitive integer, float, bool or char, the provider accepts one
compatible literal or readable scalar variable. Initialize an independent
item using the same scalar copy as `=`. A temporary source keeps its own
restitution obligation. A masked source remains inaccessible.

```corbo
let numbers = Vector<i64>::new();
let n = 10;

numbers.push(42);
numbers.new(n);
numbers.push(n);
n += 1;
// numbers contains 42, 10, 10. The caller still owns n, now 11.
```

This rule is specific to initializing a destination. Ordinary calls,
returns, `retain` and explicit `:=` keep their existing semantics.
Enums do not qualify for implicit scalar copying. Variant construction
through a provider remains open.

## Vector implementation

The installed [std::Vector](../stdlib/src/collections.crb) is a provider.
Vector computes the byte offset from the initialized count. It needs no
separate cursor, address manipulation or `unchecked` block.

```corbo
#(type:T)
pub struct Vector: storage<T>(data) {
    data: [T];

    pub new() {}

    alias push = new;

    system fn offset(self) usize {
        let count = self.data.len();

        if T::SIZE == 0 {
            return count;
        }

        return count * T::SIZE;
    }

    pub fn len(self: read) usize {
        return self.data.len();
    }

    pub fn capacity(self: read) usize {
        return self.data.capacity();
    }

    pub fn is_empty(self: read) bool {
        return self.data.len() == 0;
    }

    pub fn index(self, i: read usize) T
        leaves self - .data[i] {
        return self.data[i];
    }
}
```

For three initialized `i64` elements, `offset()` returns `3 * 8 = 24` bytes.
With a backing base of `0x1000`, the system constructs the fourth element
at `0x1018`. The system adds the offset exactly once.

The backing region starts aligned to `T::ALIGN`. The checked multiplication
uses `T::SIZE`, which already includes alignment padding. For zero-sized
types, the [existing one-byte identity charge](MEMORY_ALLOCATION.md#unsized-sequence-fields-implicit-growing-storage)
makes the byte offset equal to the count. No element carries an extra
address word. A narrowed range cannot recover growth authority.

## UnsafeAddress<T>

**Implemented for std internal use.** `UnsafeAddress<T>` identifies
a bounded storage location for `T`. It can be duplicated while preserving
the same storage identity and bounds. Copying the location leaves the
owner stack of `T` unchanged. It neither masks the current owner nor
creates a restitution obligation. It grants no access to the contents
and does not keep the reservation alive.

The existing [`Address<T>` contract](HANDLE.md#address-identity-and-dereferencing)
is unchanged. `addrof(value)` still temporarily acquires the value and
produces a scoped binding. Duplicating an `UnsafeAddress<T>` cannot
duplicate such an acquisition.

For a mutex, each descriptor must preserve the state acquisition and
its original scope bound. Only a successful lock grants access to the
protected value. Duplicating the address of the state grants no such access.

Inside std, `unsafe_addrof(value)` in an `unchecked` constructor
establishes the typed location for the `from` input. The surrounding
acquisition keeps the original masked. An `inherits` constructor copies
location metadata by initializing its field from the corresponding input
field in `unchecked`. Each successful exit must prove the same origin.
The native code using `valueof<T>` must ensure exclusive access. The
binding preserves the target's send restriction. General public use,
conversion to `Address<T>` and a standalone address cloning API remain
outside this contract.

## Mutex over an existing value

**Implemented.** The programmer declares
the value, the synchronization state and the descriptors separately.
This supersedes the earlier mutex storage provider, separate `SharedMutex`,
and last-release counter designs, including older examples in the
[placement notes](MEMORY_ALLOCATION.md#471-scope-bound-mutex-storage) and
[async API notes](../docs/design/stdlib-async.md). See the
[blocking](../stdlib/src/sync/mutex.crb) and [async](../stdlib/src/sync/asyn/mutex.crb)
implementations and the [compiler integration](../docs/stages/130-generic-mutex.md).

```corbo
let value = 40;
{
    let state = MutexState<i64>::new(value);
    {
        let a = state.mutex();
        // A second state.mutex() here would access a masked state.
        let b = a.clone();
        let c = b.clone();
        {
            let guard = c.lock();
            // The guard has exclusive access to the original value.
        }
        // Unlocking restores access through the descriptors.
    }
    // The state is available again. The value is still masked.
    let next = state.mutex();
}
// The previous owner of value can observe any updates.
```

### Scope and sharing

There are two distinct temporary acquisitions. Each has one restitution.

| Operation | Effect |
| --- | --- |
| `MutexState<T>::new(value)` | Acquire the existing `send T` and mask its previous owner. Initialize one lock inline in the state. |
| `state.mutex()` | Acquire the state and mask it for the descriptor acquisition. A second call on that state conflicts. |
| `a.clone()` | `inherits self` ties the new descriptor to the same state acquisition. The source descriptor stays usable. |
| Move a descriptor | Transfer its participation and preserve the original scope bound. |
| Successful lock | Grant one guard exclusive temporary access to the existing value. |
| End a guard | End derived access, restitute the guard's access and unlock. Both outer acquisitions remain in force. |
| End the descriptor acquisition | Restore the state once all dependent descriptors, pending operations, guards and derived accesses have ended. |
| End the state | Destroy its synchronization state once and restore the original value. Its previous owner remains responsible for destroying it. |

`MutexState<T>`, `Mutex<T>` and `MutexGuard<T>` are explicitly `scope`.
A clone can outlive the first descriptor within the same acquisition limit.
Ending that descriptor alone cannot expose the state. A worker must finish
using every dependent value before the limit, even when it runs on another
datastack. Reject any path that could destroy, replace, move or directly
access the masked state or value. A later acquisition after restitution
uses the same initialized lock.

### Protecting a sibling field

```corbo
use std::sync::MutexState;

struct Table {
    dispatcher: Dispatcher;
    mutex_state: MutexState<Dispatcher>;

    new() {
        self.dispatcher = Dispatcher::new();
        self.mutex_state = MutexState<Dispatcher>::new(self.dispatcher);
    }

    fn update(self) {
        let mutex = self.mutex_state.mutex();
        let guard = mutex.lock();
        guard.bump();
    }
}
```

The [direct field rule](HANDLE.md#direct-construction-into-a-field)
gives the fresh state the destination of the table. The dispatcher must
already be initialized. The state acquires this particular table's
dispatcher, so `self.dispatcher.bump()` fails even between lock calls.
Ending a guard releases its lock. Ending the state returns the dispatcher
to its own field for finalization. Unrelated fields stay accessible.
A whole-table transfer preserves both identities and cannot cross the
scope limit. The async variant uses the same relationship and
`mutex.lock().await`.

The state owns the lock and its address metadata. The protected `T` stays
in its original storage, including for scalars. No inline field owes an
external owner a value. [CORE-07](RULES_REVISION.md) still applies.
Descriptors preserve the bounded state location and cache the native lock address. The first
descriptor and every clone have identical layouts. No `T.clone()`,
additional storage provider, optional lock, or reference count is needed.

### Constraint inheritance

The [`inherits` contract](RETURN_CONTRACTS.md#constraint-inheritance-with-inherits)
applies to both mutex modules. `state.mutex()` acquires the state through
`from self`. In contrast, `clone(self: read) scope Mutex<T> inherits self`
keeps the existing constraints on a new descriptor. The private constructor
used by `clone()` forwards the relationship through `inherits source`.

```text
value   → temporarily acquired by state
state   → one temporary acquisition A
             ↑          ↑          ↑
             a          b          c
           first    a.clone()  b.clone()
```

The descriptors form a single compiler-side `HashSet` on the masking
layer for the state. Cloning inserts a member, moving transfers membership
and ending removes one member. The predecessor becomes available on the
path where the set becomes empty. Membership keeps the state masked
without granting any descriptor the right to bypass the lock. See the
[stack transitions](RETURN_CONTRACTS.md#one-masking-set-per-acquisition).
At runtime each descriptor identifies the same state and inline lock. Ending
`a` or `b` cannot invalidate `c` or restore `state` early. The receiver's
temporary read ends when cloning returns. The new descriptor retains the
original scope bound, any stricter caller limit, and the same restrictions
on the protected value. Only a guard can expose that value after locking.

### Implementation boundary

The final member's removal ends the mask on its path. The compiler must
prove that every use, including
cleanup on other workers, ends in time. Ordinary planned destruction
handles the state. Generated C++ never counts descriptors to rediscover
which Corbo object to destroy.

The [return contracts](RETURN_CONTRACTS.md) `from value` and `from self`
declare permitted sources. The corresponding acquisitions must be real.
`unsafe_addrof` records a location without masking its source. In particular,
the short read of a clone's receiver ends at the call boundary, while the
clone still depends on the state acquired by `state.mutex()`. Masking the
source descriptor would prevent further cloning. Treating the clone as
independent would allow premature state replacement. The same scope number
alone cannot prevent an early replacement inside that scope. See the
[guarded member sets](RETURN_CONTRACTS.md#one-masking-set-per-acquisition).

### Independent blocking and async mutexes

**Implemented.** This supersedes the shared
native Gate proposal. The import selects a distinct implementation. A clone
stays in its original family. Neither mutex wraps the other.

| Property | `std::sync` | `std::sync::asyn` |
| --- | --- | --- |
| Acquisition | `mutex.lock()` | `mutex.lock().await` |
| Exclusive access | Native mutex held until guard cleanup | `acquired` remains true until release or handoff |
| Contention | Calling thread blocks | Register a waiter and suspend the Future |
| Native mutex duration | Entire guard lifetime | Only short state and queue changes |
| Guard | `scope !send`, release on the acquiring thread | `scope`, transferable when all stored state qualifies |

A blocking guard must stay on the acquiring thread through destruction,
including cancellation. An async guard can be released by a different
worker because no native lock survives a suspension. The async operation
does not delegate to a blocking mutex or occupy a dedicated waiting thread.

### Native storage and waiting

The [native implementation](../stdlib/native/runtime/include/corbo/sync.hpp)
constructs each lock directly in the state's aligned fixed array. It
checks size and alignment at C++ compilation. Each descriptor caches the
address of the inline lock so that locking requires no access to the
protected payload. After locking, a private guard constructor reads the
state's immutable typed target binding. Only guard dereference exposes `T`.
The original state cleans the lock exactly once.

For asynchronous acquisition the [waiter](../stdlib/src/sync/asyn/mutex.crb)
lives at a stable address in the Future. The queue holds no protected values.
The first queued waiter receives a direct grant. New arrivals cannot barge
ahead between grant and poll. The operation uses the existing
[runtime poll and wake interface](../stdlib/native/runtime/include/corbo/runtime.h).

1. Keep the state and the receiver live through the complete attempt. Initialize one waiter at a stable address.
2. On each poll call `native.poll(waiter, context.waker)`. The availability
   check and queue insertion share one critical section. A repeated poll
   updates the waker in place. Return Pending to the scheduler on contention.
3. On Ready construct the private `MutexGuard<T>` in the planned result
   storage in the same poll. There is no suspension between acquisition
   and publication.
4. On cancellation before success call `native.cancel(waiter)` before
   ending the receiver acquisition or reclaiming the waiter. If release
   already granted access, pass that grant on or clear `acquired`. After
   success, ordinary guard cleanup handles an uncollected result.
5. Copy the revocable waker under the lock and notify after unlocking.
   Never access a removed waiter after releasing the native lock. Cleanup
   ends all derived use of the target before handing access to another waiter.

### Mutex acceptance checks

- Protect a non-cloneable send value. Verify stable identity and changes
  after restitution. Reject a non-send target and a second independent
  acquisition of the protected value.
- Reject a second `state.mutex()` while the first acquisition remains
  active. Permit cloning the first descriptor repeatedly and cloning a
  clone. Verify that every descriptor reaches the same native lock.
- End the first descriptor before a clone. Verify the clone still works
  and state replacement remains forbidden. Restore the state once, reuse
  it for another acquisition, then restore the original value once when
  the state ends. Only the original owner may finally destroy the value.
- Verify that cloning ends the short receiver read. Keep persistent
  restrictions and the original acquisition on each path. Reject an
  implementation that substitutes the address of an unrelated state.
- Reject escaping clones, guards, waiters and derived access. Exercise
  both implementations with a worker joined within the scope. Check early
  exits and verify exactly one native lock construction and destruction.
- Reject transferring a blocking guard to another thread. Test that an
  async guard can resume and release on a different worker when send.
- Poll a contended lock repeatedly, then race release with suspension and
  cancellation. Verify no duplicate waiter, lost wakeup, stranded grant,
  second guard or access to a reclaimed frame.

## Repeated construction

The initialized prefix belongs to the provider. Its length lives in the
sequence descriptor. Self-contained elements need no individual owner
records between insertions. Indexing still creates a checked acquisition
of the selected element. A live conflicting acquisition prevents another
insertion. Cleanup visits the actual initialized items in reverse order.

An item may contain a separately reserved scalar buffer. Each prepared
slot receives its own bounded child region. The parent records that child's
reservation and byte offset. Removing the item finalizes it before releasing
the child and retiring the slot metadata. This permits repeated construction
without sharing one backing reservation among live items. Scoped receipts
and other outstanding external identities still require individual evidence.
See [Stage 115](../docs/stages/115-stdlib-completion.md) for the review decisions.
The existing raw sequence operation `[T].push(value)` retains its own
contract. The [raw sequence reproducer](../docs/reproducers/std-freeze/clients/repeat.crb)
and the [Vector loop](../stdlib/tests/vector.crb) exercise different operations.

## Acceptance checks

- Verify the target field determines the range even when other fields
  precede it. Check implicit zero for a single value and preserve ordinary
  initialization checks for both single values and fixed arrays.
- Verify both call spellings through the normal pipeline, including rejection
  of inaccessible constructors, wrong arguments and direct system calls.
- Reject aliases on ordinary types, aliases of other operations and aliases
  with independent visibility.
- Verify that three `i64` items give a 24-byte offset. Check padding,
  zero-sized elements, arithmetic overflow, misalignment, occupied positions
  and selection of the declared field when several regions exist.
- Construct a composite in its final storage, access it through `index`,
  restore the acquisition and verify one cleanup for each initialized item.
- Append a scalar literal and the same variable twice. Verify independent
  contents, the source's availability and the original `:=` obligation.
- Run a loop that appends three bytes, verify length and contents, then
  check capacity exhaustion and forbidden growth through narrowed bounds.
