# Corbo — Storage providers

**Status** — Growing sequence providers are implemented through native
execution. Single-value and fixed-array targets are approved for future
implementation. See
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

**Design decision, pending implementation.** `UnsafeAddress<T>` identifies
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

Inside `unchecked`, `unsafe_addrof(value)` obtains the location and
`address.clone()` duplicates it. The author of `valueof<T>(address)` must
guarantee valid, exclusive access to a live, initialized target. The
general scope and thread-transfer rules for `UnsafeAddress<T>` remain
open. No conversion to `Address<T>` is implied.

## Mutex over an existing value

**Approved design, pending implementation.** The programmer declares
the value, the synchronization state and the descriptors separately.
This supersedes the earlier mutex storage provider, separate `SharedMutex`,
and last-release counter designs, including older examples in the
[placement notes](MEMORY_ALLOCATION.md#471-scope-bound-mutex-storage) and
[async API notes](../docs/design/stdlib-async.md). The installed
[blocking](../stdlib/src/sync/mutex.crb) and [async](../stdlib/src/sync/asyn/mutex.crb)
implementations still use the integer-only [native gate](../stdlib/native/runtime/include/corbo/sync.hpp).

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

The state owns the lock and its address metadata. The protected `T` stays
in its original storage, including for scalars. No inline field owes an
external owner a value. [CORE-07](RULES_REVISION.md) still applies.
Descriptors need only the bounded address of their state. The first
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
At runtime each descriptor contains only the bounded address of the state. Ending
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

**Approved decision, pending implementation.** This supersedes the shared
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

### Proposed blocking implementation

Module `std::sync`. The two private `Mutex` constructors distinguish the
initial acquisition from a descriptor clone. The public state method is
the only entry point for the initial acquisition. The guard constructor
acquires the native mutex on the calling thread.

```corbo
#(type:T)
pub struct MutexState: scope {
    target: UnsafeAddress<T>;
    native: BlockingLock;

    pub new(value: send T) from value {
        unchecked {
            self.target = unsafe_addrof(value);
            self.native = BlockingLock::new();
        }
    }

    pub fn mutex(self) scope Mutex<T> from self {
        return Mutex<T>::new(self);
    }
}

#(type:T)
pub struct Mutex: scope {
    state: UnsafeAddress<MutexState<T>>;

    new(state: MutexState<T>) from state {
        unchecked {
            self.state = unsafe_addrof(state);
        }
    }

    new(source: read Mutex<T>) inherits source {
        unchecked {
            self.state = source.state.clone();
        }
    }

    pub fn clone(self: read) scope Mutex<T> inherits self {
        return Mutex<T>::new(self);
    }

    pub fn lock(self) scope MutexGuard<T> {
        return MutexGuard<T>::new(self);
    }
}

#(type:T)
pub struct MutexGuard: scope !send {
    state: UnsafeAddress<MutexState<T>>;

    new(source: read Mutex<T>) {
        unchecked {
            blocking_acquire(source.state);
            self.state = source.state.clone();
        }
    }

    pub fn deref(self) T from self {
        unchecked {
            return valueof<T>(locked_target(self.state));
        }
    }

    fn clean(self) {
        unchecked { blocking_leave(self.state); }
    }
}
```

The proposed inline native field has the following implementation.
`blocking_acquire` and `blocking_leave` select that field at its saved
offset and call the corresponding operation.

```cpp
struct BlockingLock {
    std::mutex lock;

    void acquire() { lock.lock(); }
    void leave() { lock.unlock(); }
};
```

### Proposed async implementation

Module `std::sync::asyn` defines its own three types. Its private
`acquire_guard` operation polls for access and constructs a guard only
on success. The private guard constructor records the state address
without attempting a second acquisition.

```corbo
#(type:T)
pub struct MutexState: scope {
    target: UnsafeAddress<T>;
    native: AsyncLock;

    pub new(value: send T) from value {
        unchecked {
            self.target = unsafe_addrof(value);
            self.native = AsyncLock::new();
        }
    }

    pub fn mutex(self) scope Mutex<T> from self {
        return Mutex<T>::new(self);
    }
}

#(type:T)
pub struct Mutex: scope {
    state: UnsafeAddress<MutexState<T>>;

    new(state: MutexState<T>) from state {
        unchecked {
            self.state = unsafe_addrof(state);
        }
    }

    new(source: read Mutex<T>) inherits source {
        unchecked {
            self.state = source.state.clone();
        }
    }

    pub fn clone(self: read) scope Mutex<T> inherits self {
        return Mutex<T>::new(self);
    }

    pub async fn lock(self) scope MutexGuard<T> {
        return acquire_guard(self).await;
    }
}

#(type:T)
pub struct MutexGuard: scope {
    state: UnsafeAddress<MutexState<T>>;

    new(source: read Mutex<T>) {
        unchecked {
            self.state = source.state.clone();
        }
    }

    pub fn deref(self) T from self {
        unchecked {
            return valueof<T>(locked_target(self.state));
        }
    }

    fn clean(self) {
        unchecked { async_leave(self.state); }
    }
}
```

The proposed native state uses one stable waiter per pending lock operation.
The waiter's links live in its Future frame. Queue operations below run
under the short native lock. The queue holds no protected values. Selecting
the oldest waiter and passing access to it directly is a proposed policy.
A new arrival cannot take access between selection and the selected poll.

```cpp
struct AsyncLock {
    struct Waiter {
        enum Phase { Fresh, Queued, Granted, Consumed } phase = Fresh;
        CorboWaker wake{};
        Waiter* prev = nullptr;
        Waiter* next = nullptr;
    };

    std::mutex lock;
    bool acquired = false;
    Waiter* first = nullptr;
    Waiter* last = nullptr;

    CorboPoll poll(Waiter& w, CorboWaker wake) {
        std::lock_guard<std::mutex> guard(lock);
        if (w.phase == Waiter::Consumed) std::abort();
        if (w.phase == Waiter::Queued) {
            w.wake = wake;
            return CORBO_PENDING;
        }
        if (w.phase == Waiter::Fresh && acquired) {
            w.phase = Waiter::Queued;
            w.wake = wake;
            w.prev = last;
            if (last) last->next = &w;
            else first = &w;
            last = &w;
            return CORBO_PENDING;
        }
        // Free on entry, or granted exclusively to this waiter.
        acquired = true;
        w.phase = Waiter::Consumed;
        return CORBO_READY;
    }

    void unlink_locked(Waiter& w) {
        if (w.prev) w.prev->next = w.next;
        else first = w.next;
        if (w.next) w.next->prev = w.prev;
        else last = w.prev;
        w.prev = w.next = nullptr;
    }

    CorboWaker handoff_locked() {
        if (!first) {
            acquired = false;
            return {};
        }
        Waiter& w = *first;
        unlink_locked(w);
        w.phase = Waiter::Granted;
        return w.wake;
    }

    void leave() {
        CorboWaker next{};
        {
            std::lock_guard<std::mutex> guard(lock);
            next = handoff_locked();
        }
        if (next.runtime) corbo_wake(next);
    }

    void cancel(Waiter& w) {
        CorboWaker next{};
        {
            std::lock_guard<std::mutex> guard(lock);
            if (w.phase == Waiter::Queued) unlink_locked(w);
            if (w.phase == Waiter::Granted) next = handoff_locked();
            w.phase = Waiter::Consumed;
        }
        if (next.runtime) corbo_wake(next);
    }
};
```

The `async_leave` helper calls `leave()` on the inline async lock. The wait operation uses the existing
[runtime poll and wake interface](../stdlib/native/runtime/include/corbo/runtime.h).
Its proposed typed behavior is as follows.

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

### Proposed native storage boundary

Both sketches are proposals for review. The only lock storage belongs to
the caller's explicit `MutexState<T>`. The native field needs a known size
and alignment in the target ABI. Construct the lock directly at that
field's final address and run its destructor once during state cleanup.
Never assign or relocate a live native mutex. A descriptor's cleanup
requires no native ownership operation.

The proposed private `locked_target` operation reads the immutable
`target` binding at its saved field offset while a guard holds the lock.
It preserves the original type, bounds and restrictions. No operation
recovers a second independent owner of the whole shared state. Restricted
native access to the lock field is necessary even before acquisition.
Only guard dereference may use `valueof<T>` on the protected target.
No public constructor may manufacture a guard from a raw location.

The inline native field binding, acquisition dependencies and typed wait
for `acquire_guard` still need integration. The current async wrapper
offloads a blocking call. The proposed wait must suspend through ordinary
Future machinery and preserve the guard's caller scope. None of the std
helper names grants compiler privileges.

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
