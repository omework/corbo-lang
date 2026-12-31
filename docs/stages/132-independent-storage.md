# Stage 132 — Independent storage and conditional acquisition

[Storage rules](../../specs/STORAGE.md#independently-destructible-targets) · [Native interface](../../specs/CPP_INTEROP.md#independent-allocation-identities) · [Test record](../cycles/INDEPENDENT_STORAGE.md)

A scope can end while native code still needs an object. Conversely, native
code can release that object while the Corbo descriptor still exists. Keeping
an ordinary stack address across the boundary would make both cases unsafe.

## Checked use

```corbo
use std::WeakHandler;

fn main() {
    let h = WeakHandler<i64>::new(41);
    if let number := *h {
        number += 1;
    }
    h.free();
}
```

The scalar initializer is copied. The conditional binding acquires the
actual stored scalar temporarily. It is restituted at the end of the block.
`*h` calls `h.deref_opt()` and produces `Option<T>`. An absent value has
no payload. The syntax rule requiring conditional dereference remains
**provisional and to be challenged**. Explicit release and generation
checks are separate from that choice of syntax.

## Front end

1. The grammar recognizes `alias new = !auto new;` only as a storage alias.
   The AST preserves the reserved constructor token and its location.
   The resolver declares that alias in the provider namespace. It resolves
   unshadowed `runtime::resolve<T>` and `runtime::free` inside `unchecked`.
2. Declaration resolution requires one private `StaticAddress<T>` field
   selected by `storage<T>(data)`, one alias and no competing constructor,
   unconditional dereference or offset method. It saves the conditional
   method, target field and standard Option variant identities.
3. Call analysis substitutes T and reuses the storage initializer for
   overload selection, visibility, parameter contracts and scalar copying.
   The saved allocation operation records the specialization. The stored
   type graph checks send and rejects a scope limit inside the target.
   Unused type arguments do not add stored fields.
4. Execution flow prepares the target and invokes the constructor there.
   Publication requires a definitively initialized value. Ownership ends
   its temporary construction bindings without scheduling target cleanup.
   Only the descriptor has ordinary scope cleanup.
5. The hit edge of a lookup forms the bounded address of the logical
   `Target` child and uses the same acquisition operation as `valueof`.
   The temporary address describes the location. The acquired payload owes
   restitution to the target, so the address temporary may end immediately.
   The result contains that possession directly, including for scalars.
   The miss edge creates `None` and never opens a target address.
6. Each successful `deref_opt` return must name the actual target storage
   in the guarded return proof. A fresh `Some` would violate the protocol.
   An outstanding acquisition prevents checked reuse or release of its owner.

## Handing off the allocation

`WeakHandler<T>.into_static()` uses the ordinary `drops` method contract.
The call requires `unchecked` because the resulting `StaticAddress<T>`
can cross into native code. An acquisition through `deref_opt` must already
have ended. The caller loses the handler once the method returns.

The resolver restricts `runtime::into_static` to std. Call typing checks
that its argument is the consuming method's receiver and derives `T` from
the provider. The `TransferStaticKey` instruction reads the descriptor
field and writes the two identity words into the ordinary result slot.
Only the descriptor needs result storage. The existing segment, cleanup
and generation remain registered until explicit release. See the
[host example](134-extern.md#creating-an-object-in-corbo-for-a-c-caller).

## Placement and emission

The Corbo descriptor has two 64-bit words on the supported ABI. The logical
target adds no inline bytes. The planner uses its existing prepared destination
for the constructor result. It never schedules a lexical reservation or
cursor reset for the separate target. Growth capacity and alignment come
from the same saved layout and region policy as other prepared destinations.
A target can own bounded child regions on its segment.

The executable IR reserves an independent segment before construction,
publishes the key only on completion and supplies the existing typed finalizer
and region context. Cleanup can therefore run on a later explicit free from
either language. Generated C++ passes the address of this descriptor into
native blocks as `const void* const`. The public C++ wrapper copies the two
words while the descriptor is live and offers no field access or assignment.
It does not pin the target. An address into a lexical scope must never be
saved as a substitute for the key.

## Runtime invariants

- Each published slot has a generation, a bounded root binding and optional
  typed cleanup. The segment uses the caller's virtual capacity with on-demand
  backing. A growing child is recorded against the same prepared root so that
  explicit release reclaims the child as well.
- Under the table mutex, lookup checks the slot, generation and nonempty
  binding. Release clears the binding first. A stale release returns false.
- The runtime unlocks before calling cleanup. Cleanup can enter the runtime
  again. The slot is recycled only after the segment is released. Its next
  allocation uses a new generation. An exhausted generation retires the slot.
- The only allocation states are Available and Freed. There is no acquisition
  counter. If a target is shared, both languages must serialize the complete
  access through restitution and explicit release with one mutex.
- Scope exit discards the descriptor. Omitting explicit release leaks the
  target. Valid use requires a common runtime instance. No identity survives
  process restart.

## Current placement boundary

The provider supports scalar initialization and accessible struct
constructors. A constructor whose contract can carry earlier storage,
including a retained argument declared with `from`, cannot currently prove
that storage survives independent release. The planner rejects that placement
with E0604. Construct nested fields in place from independent inputs instead.
No existing object is relocated. This limitation also applies to a broad
contract whose implementation happens to return independent data.

The same lifetime condition applies after construction. A mutation such
as `item.child.value = 42` changes existing bytes. In contrast, if
`item.child = Child::new(42)` would leave a binding to a lexical slot,
that slot can disappear while native code still holds a key. After solving
call attachments, planning checks each holder and retainer back to its
target. E0604 prevents the link whether the assignment occurs directly,
inside a helper taking the item or inside a helper taking the descriptor.
