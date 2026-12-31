# Native runtime attachment and scope management

[Interoperability contract](../../specs/CPP_INTEROP.md#memory-scopes-for-unchecked-and-native-blocks) · [Native operands](65-native-blocks.md) · [Runtime API](../RUNTIME.md)

A synchronous C++ call can use the current Corbo datastack without opening
a new one. The compiler knows the native call boundary and the bindings
that cross it. The private objects constructed by C++ never enter the
compiler's memory plan.

## Calling from Corbo

```corbo
#(datastack:region_size=4K)
fn main() {
    unchecked {
        @c++ {
            auto storage = runtime.reserve(64, 8);
            auto root = storage.binding();
            auto* bytes = corbo_address_access(
                root.stack, root.address, 0, 3, 1);
            std::memcpy(bytes, "abc", 3);
        }
    }
}
```

`runtime` is a C++ local supplied by the compiler inside `@c++`. No
Corbo keyword or special identifier is needed. A regular C++ local uses
ordinary C++ storage. The example reserves 64 virtual bytes on the
current workspace and requests access to three bytes. The local
`corbo::Reservation` retires its whole root on destruction. Never
manually release its binding. An owner with a nontrivial payload must
finish that payload before destroying the storage member.

## Compilation

1. The existing `unchecked` block enters an ordinary lexical scope.
   Its planned locals, acquisitions and exit actions can span several
   native calls. Its enclosing execution flow handles early Corbo exits.
   The compiler needs no additional runtime floor for those planned locals.
2. The AST supplies `MemoryInput::NativeAccess`. At the indexed
   `OpaqueEffect` instruction, the memory planner completes it as
   `MemoryScopeMutation::NativeScope`. This balanced operation creates
   no predicted reservations. A loop executes the same boundary anew
   on each visit.
3. Lowering requires the matching plan and ordinary validated native
   operands. `Instruction::NativeCpp` carries the saved allocation
   context. The effective region size follows block, incoming caller
   context and declaration fallback in that order. Zero means no
   explicit capacity was supplied.
4. Generated C++ attaches to the invocation's workspace with the
   startup configuration, current executor if any, and effective
   region size. A `corbo::NativeScope` surrounds the operand bindings
   and opaque C++ body. Its lifetime ends after the C++ locals. There
   is no user call to `release_scope()` and no native owner table.
   The boundary ends synchronously before a later yield or await.

## Calling a native library

A library linked to the [same runtime](133-shared-runtime.md) can include
`<corbo/boot.hpp>` and call `corbo::runtime.current()` directly. The generated
native boundary selects the active workspace and region policy, then restores
the enclosing context. The explicit attachment form below remains available.


Include [corbo/runtime.hpp](../../stdlib/native/runtime/include/corbo/runtime.hpp)
in the C++ library. Pass the attachment by value or pass the address of
its `context` through a synchronous opaque callback.

```cpp
void process(const void* live_context) noexcept {
    const auto runtime = corbo::Runtime::attach(live_context);
    auto scratch = runtime.reserve(128, 8);
    // Use scratch.binding() for bounded access.
}

// From the native block, call process(&runtime.context).
```

The pointer must designate a valid `corbo::Context` with the matching
layout. It cannot be an address of a vector, configuration, executor or
stack. The attachment copies the context fields. It neither owns the
services nor extends their lifetime. Refresh the attachment for each
new workspace or executor. A synchronous attachment never starts workers.
A standalone host can create `corbo::Runtime` and use `current()`. Its
`execution()` lazily opens the executor. Finish all users before closing
the owner. Keep simultaneous independent executions on separate workspaces.

`runtime.create<T>(args...)` constructs a C++ owner using its
`T(const corbo::Attachment&, args...)` constructor. Store the attachment by
value if the owner needs it. The owner defines how to construct and
finalize its contents. Never copy a scoped pointer into a surviving
object. Copy the contents to the destination's own storage.

## Creating a local with cleanup

Use a typed C++ owner when the library already supplies one. Its
destructor is the single cleanup entry. For a raw ABI value whose
initializer and finalizer are separate, use the five-argument overload.
It accepts usable bytes, alignment, forbidden tail bytes, initialization
and finalization. Here a tiny byte payload illustrates the order.

```cpp
void process_bytes(corbo::Attachment runtime, unsigned& calls) noexcept {
    auto item = runtime.create(8, 8, 0,
        [](CorboBinding b) noexcept {
            auto* p = corbo_address_access(b.stack, b.address, 0, 1, 1);
            *static_cast<unsigned char*>(p) = 42;
        },
        [&calls](CorboBinding b) noexcept {
            auto* p = corbo_address_read(b.stack, b.address, 0, 1, 1);
            if (*static_cast<const unsigned char*>(p) == 42) ++calls;
        });
    // item.binding() designates the initialized root until item dies.
}
```

The example's 8-byte layout belongs to this fixture. Use the actual
compiler ABI layout and typed operations for a Corbo type. Both
callbacks must be nonthrowing. Initialization must complete in place
before it returns. A fallible operation needs to resolve failure before
publishing a constructed owner. The finalizer must perform the complete
typed cleanup, including any required `clean()` and child destruction.
It must leave release of the root to the owner.

`corbo::Local<Finalize>` holds one `Reservation` and the finalizer by
value. It cannot be copied or moved. Its destructor calls the finalizer
once before the reservation member releases the root. This happens in
reverse local destruction order on ordinary returns, including early
returns. C++ must keep captured resources live until this point. No
callback runs under the allocator lock. A process abort cannot promise
destructor execution.

`reserve()` remains raw byte storage. Use it for scratch bytes only or
as part of an owner that supplies its own typed destruction. No user
code can infer a Corbo finalizer from a raw pointer. An attached view
or an item installed directly in an existing container must never be
wrapped as an independent local owner.

## Closing the boundary

One floor covers descriptors and regions. `corbo_stack_mark` saves nesting
and protects the entry cursor. Typed cleanup retires roots via the existing
`corbo_stack_release`. The guard calls `corbo_stack_leave`, which validates
stack identity and nesting, restores the previous floor and trims only
the dead suffix. `corbo_stack_reset` remains strict and fails if any
reservation remains above the floor. Both can expose a newly dead
suffix. Finalizers have already run before release.

A String inserted into a pre-existing vector occupies the next prepared
slot inside the vector region. Its fresh byte region may lie above the
native entry cursor. Construct that region with `corbo_reserve_item_region`
and publish the initialized byte prefix and item in order. When the block
exits, this child remains attached to the vector. A dead temporary below
the child can delay physical reclamation until the item is removed.
The existing shrink and whole-region release paths handle both cases.
No cursor reset can invalidate a surviving value.

## Reclamation during execution

An attachment configures the current workspace. For example, inside
`@c++` call `runtime.set_reclaim_threshold(4ULL * 1024 * 1024)` to
batch 4 MiB of eligible backing, or `runtime.set_reclaim_threshold(0)`
to restore immediate reclamation. The same methods work on the
standalone C++ runtime's primary stack. The C equivalent is
`corbo_stack_set_reclaim_threshold(stack, bytes)`.

The setting persists on that datastack across scope exits. An unrelated
stack, including a new task workspace, starts with immediate reclamation.
A threshold change applies to the current dead suffix immediately.
For an explicit flush, `corbo_stack_reclaim(stack)` returns the number of
bytes it decommitted, even below threshold. It leaves the policy intact.

The [native memory kernel](52-native-runtime.md#os-backing-and-forbidden-tails)
only considers whole committed pages past the cursor. A 64 MiB reservation
with two touched pages can supply at most two pages towards a threshold.
Retiring a local may expose zero pages. A decommit never invokes a
destructor. The compiled main closes the stack directly at shutdown.

## Vectors

`@c++` blocks receive the [vector header](../../stdlib/native/runtime/include/corbo/vector.hpp)
from the compiler. External C++17 clients include `<corbo/vector.hpp>` and link
`corbo_runtime`. The driver embeds both headers in native and CMake builds.
No new Corbo syntax, type rule or runtime ABI record is needed.

```cpp
// field is the CorboBinding of the existing data descriptor.
auto values = corbo::Vector<int64_t>::attach(field);
values.push(10);
values.index(0).store(21);

auto local = runtime.create<corbo::Vector<int64_t>>();
local.push(21);
values.push(local.index(0).load());
```

An attachment points to the same descriptor through a binding stored by
value. Its destruction leaves the vector untouched. `local` owns two
reservations. Its region uses the current allocation context. For a
standalone runtime, pass a nonzero region size in bytes as the factory
argument. The explicit size overrides only that new region. Capacity
excludes the forbidden tail and padding. No executor is needed.

[Sequence](../../stdlib/native/runtime/include/corbo/sequence.hpp)
implements initialization, item lookup, queries, publication and removal
for both generated code and the SDK. It preserves ABI 5's two descriptor
words and uses the position's actual backing stack. The element adapter
constructs in the prepared slot. Only successful completion publishes
the count. Arithmetic overflow, capacity exhaustion, invalid indices,
missing growth authority and empty removal are fatal.

Each removal calls the typed finalizer while all item storage is valid,
then shrinks the position and updates the count. Owner destruction
removes remaining items in reverse order before the two reservation
destructors run. A String item has a separate slot-owned region.
The nested bytes outlive the native temporary that supplied them.
See [the interface and specialization contract](../../specs/CPP_INTEROP.md#a-vector-attached-to-an-existing-region).

| Regression | Evidence |
| --- | --- |
| [Scalar round trip](../../tests/support/native_vector.crb) | Corbo creates a 4 KiB vector. The native block creates a 1 KiB vector and updates the original in place. Corbo observes the values, appends, and clears. |
| [String round trip](../../tests/support/native_scope.crb) | C++ copies bytes into an older vector and destroys the source. Corbo reads and drops the String. |
| [CMake user adapter](../../tests/packages/cmake.rs) | A header specializes `VectorItem`. C++ drops a Corbo-created item, constructs its replacement, and destroys its own local item. Corbo cleans the replacement once. |
| [Runtime tests](../../stdlib/native/runtime/tests/runtime.cpp) | Cross-stack backing, embedded descriptor, byte capacity, occupied memory, reverse cleanup, slot reuse and isolated fatal failures. |

## Verification and limits

[The std transfer matrix](../cycles/CPP_STD_TRANSFERS.md) records which types
were read from Corbo and which native constructions were recovered after
the block exited. It separates public header support from internal ABI tests.

[The verification record](../cycles/NATIVE_SCOPES.md) covers nested
scopes, foreign and out-of-order marks, typed cleanup, repeated execution,
task workspaces and a [Corbo Vector of Strings](../../tests/support/native_scope.crb).
The SDK supports explicit item adapters. Automatic application type bindings
and generated exports for application methods remain separate work. Arbitrary raw C++ allocations must be paired with their
own cleanup. A forgotten raw reservation can keep storage live. The
boundary provides no recovery for invalid unchecked code.
