# Corbo and C++ interoperability

**Design specification · in process · C++17 · runtime ABI 5 baseline**

This specification describes how Corbo and C++ share data and call each
other within one process. Either language can provide the application
entry point. A C++ library called by Corbo and a C++ application embedding
Corbo need the same rules for storage, type compatibility and cleanup.

| Operation | What crosses the boundary | Example |
| --- | --- | --- |
| Read a value | An independent value and any explicit conversion | A reporting library reads a counter into a snapshot |
| Operate on shared storage | The live descriptor and access to its backing region | A C++ library appends a sample to a Corbo vector |
| Invoke application logic | A call context, arguments and the receiver's binding when applicable | A C++ host calls a Corbo method to acknowledge completed work |

The central design question is **what must accompany an address for this
operation?** Reading a counter does not require the object's destruction
plan. Growing a region or retiring a reservation requires more information
than a pointer can convey.

## How to read this specification

- **Approved** records an agreed requirement. It can precede implementation.
- **Existing** describes the current compiler or native runtime. Its private
  C++ names are implementation details.
- **Proposed** describes one way to implement a requirement. In particular,
  the compact representations below have not been adopted.
- **Measured** and **tested** apply only to the configurations and paths
  identified in the [verification section](#verification-and-evidence).
- **Open** marks a decision or missing proof. Examples do not authorize a
  change to language semantics, the native ABI or exported syntax.

| Topic | Question |
| --- | --- |
| [Authority](#authority-and-direction-of-calls) and [native std](#native-std-operations-and-application-types) | Which side owns a value, and which side implements an operation? |
| [Boundary](#what-the-boundary-guarantees) and [support today](#existing-foundation) | What does the compiler prove, and what must the foreign caller guarantee? |
| [Shared startup](#shared-startup) and [runtime lifecycle](#runtime-lifecycle) | Who boots the runtime and how does each call find its workspace? |
| [Address records](#address-records-and-their-cost) | Why does a 12-byte value in the prototype need a 72-byte mapping? |
| [Smaller representations](#choosing-the-smallest-sufficient-representation) | When is a pointer enough, and where must the rest of the information live? |
| [Mapping](#mapping-an-address) and [layout](#type-representation) | Which bytes can C++ read or construct in place? |
| [Vector](#a-vector-attached-to-an-existing-region) and [user types](#matching-a-user-defined-element) | How can two implementations share one live container? |
| [Embedded Corbo](#embedded-corbo-in-a-cpp-host) | Which C++ variables can a Corbo block use? |
| [Bindings](#calling-compiled-corbo-functions) and [cleanup](#ownership-and-cleanup) | How does a host invoke Corbo and handle the result? |
| [Native block scopes](#memory-scopes-for-unchecked-and-native-blocks) | Which temporaries can the planner reclaim together when C++ returns? |
| [Execution](#concurrency-suspension-and-shutdown) and [failure](#errors-and-native-failures) | What can outlive a call and what happens on failure? |
| [Build](#generation-and-build-integration) and [verification](#verification-and-evidence) | How do we prove that the interface works and measure its cost? |

## Authority and direction of calls

**Approved.** Corbo remains the source of truth for Corbo objects, their
storage and the behavior of compiled Corbo functions. The host controls
its own data and application lifecycle. Providing the process entry point
does not transfer ownership of objects between languages.

- **Corbo calls a C++ library.** Corbo supplies the authorized inputs to
  the native operation. The library may convert values for its own use or
  operate directly on compatible shared storage.
- **A C++ host calls Corbo.** The host creates a Corbo environment or
  attaches to one that already exists. A generated binding supplies the
  context, arguments and any receiver location to the compiled function.
  A method that updates its receiver acts on the original Corbo object.

Application-specific types, conversions and callback policy belong in the
integration code. The compiler and shared runtime remain independent of
the particular host or library. Whoever creates the environment is
responsible for shutting it down. Attached users never destroy it.

## Native std operations and application types

**Approved.** Implement C++ equivalents of Corbo builtins and std types
directly in C++. Match their public operations and physical storage contracts.
For example, C++ `Vector<T>` acts on the original sequence descriptor and
backing region. This supersedes the earlier suggestion to route every std
operation through a generated Corbo function. Ordinary callable bindings
remain a separate mechanism for invoking Corbo application logic.

The developer decides which fields to copy and which to access in place.
For example, a C++ report can hold a snapshot of a sample count and an
attached Corbo vector. Appending a sample changes the vector immediately.
The copied count remains unchanged until the application refreshes it.

When both languages define the same element type, C++ can construct it
directly in a Corbo vector slot. Both definitions must agree on layout,
value representation, construction and destruction. Generate static
checks for size, alignment and field offsets against the concrete Corbo
layout. The developer supplies equivalent behavior. Native composition
does not require a generated C++ class for every Corbo declaration.

## What the boundary guarantees

- C++ and Corbo can run in one process. A host can keep using its own
  allocators while the [native runtime](../stdlib/native/runtime/README.md)
  manages Corbo datastacks. Each side releases the storage it allocated.
- Corbo compilation follows the normal pipeline, including ownership
  validation and memory planning. A C++ caller is outside those proofs,
  just as user-written code in an `unchecked` block is. Violating a
  precondition can cause undefined behavior.
- Do not rebuild owner stacks, track masks or outstanding restitution, scan
  live objects, or add alias, lifetime or permission checks in C++. No
  wrapper registry, reference counting or per-call validation pass.
- Execute the already planned operations. Construction, required effects,
  restitution, finalization and storage release still occur in their
  prescribed order. Keep existing bounds, capacity, synchronization,
  commitment and fatal failure behavior. An explicit `guarantee` still
  runs. The interface adds no checks of its own.
- Preserve fixed addresses and the concrete compiler layout. Share the
  runtime storage primitives between native and compiled operations.
  Avoid extra allocations, payload copies and dynamic dispatch. Measure
  any overhead against equivalent generated calls before claiming parity.

The host must keep the runtime and backing storage alive, use only valid
active positions and respect `read`, `retain`, `send`, `scope` and result
relationships. A native alias does not create another independent owner.
The host must honor the [backend access promises](BACKEND_OPTIMIZATIONS.md)
even when a C++ signature cannot express them.

## Existing foundation

[ABI 5](../stdlib/native/runtime/include/corbo/runtime.h) exposes
`CorboStack` for storage and `CorboRuntime` for async execution. The
[emitter](../compiler/src/backend/cpp.rs) can omit the process entry with
`CORBO_NO_MAIN`. Its `corbo_entry(CorboStack*)` runs a program. It does
not export individual functions, constructors or types.

### Two different directions

**Existing.** A Corbo application can use [CMake dependencies](EXTERNAL_DEPENDENCIES.md)
and [native blocks](../docs/stages/65-native-blocks.md). An `unchecked`
block can obtain an address with `addrof` and pass it to `@c++`. A constant
pointer binding keeps the pointer variable fixed. It does not keep the
pointee alive or prevent another thread from modifying it. `valueof` is
subject to the native caller's validity obligations.

**Problem.** A C++ host needs to initiate calls outside a Corbo native
block. A generated internal function may expect hidden storage, actual
type arguments or a particular continuation. Calling its compiler-private
C++ symbol by hand ties the host to those details. Starting `corbo_entry`
on every request would rerun the program.

**Approved direction.** Keep native storage operations and application entry points
separate. Use [callable bindings](#calling-compiled-corbo-functions) for
the latter. A valid vector experiment in an `@c++` block demonstrates
shared storage. It does not demonstrate a standalone host calling an
exported Corbo method.

## Runtime lifecycle

**Problem.** A capacity of 64 MiB and a worker count of four describe how
to create an environment. Repeating those settings cannot locate a live
object, its backing region or a pending task. Opening a second stack would
create a different cursor and reservation history. Opening a second
executor would give pending work another scheduler.

**Approved.** A C++ host and Corbo can use the same process address space
and separate allocators. Attaching to live Corbo storage requires no new
virtual mapping. C++ must never pass a Corbo slot to `delete` or `free`.
The Corbo runtime must never retire a host allocation as a stack slot.

| Operation | Standalone creator | Attached caller |
| --- | --- | --- |
| Start | Open the configured stack and initialize services as needed | Receive the existing context for this invocation |
| Use | Reserve and release through the ordinary plans | Enter with the supplied workspace and actual object bindings |
| Stop using | Finish calls, drain work and finalize values in dependency order | Finish the operation and stop using the supplied addresses |
| Shutdown | Close owned resources after their last use | No shutdown action |

**Existing.** `CorboRuntimeConfig` contains an ABI version, a worker count
and a datastack capacity. The native stack and executor are separate
opaque resources. A synchronous access can operate without an executor.

### Shared startup

**[Implemented lifecycle](../docs/stages/133-shared-runtime.md).** The application boots one
shared Corbo runtime at startup. Either language can supply the process
entry point. The entry point owns startup and shutdown. A call across
the language boundary reuses the running environment.

| Entry point | Startup | During execution |
| --- | --- | --- |
| Corbo `main` | Generated startup establishes the environment from Corbo configuration. | Native blocks and C++ libraries use that environment. A callback into Corbo uses a generated callable binding. |
| C++ `main` | The host boots the same runtime before its first Corbo call. | The host invokes selected compiled functions or methods through generated bindings. No Corbo `main` needs to run for each call. |

Expose the shared instance through `<corbo/boot.hpp>`. Keep its definition
and access to the active thread context in the compiled runtime library.
The executable and participating modules must resolve the same instance.
Compiling a private runtime into each shared library could give a callback
a different workspace and storage registry from the code that invoked it.

Boot is explicit for a C++ host. For a library built from `bridge.crb`
the generated header includes the boot API. Here `increment` takes an
ordinary `i64` parameter in Corbo.

```cpp
#include "bridge.hpp"

int main() {
    corbo::runtime.boot();
    const auto n = corbo::runtime.allocate<int64_t>(41);
    bridge::increment(n);
    corbo::free(n);
    corbo::runtime.shutdown();
}
```

**One runtime, changing workspaces.** The singleton supplies shared
configuration and services. A thread-local active context selects the
current datastack, effective region size and applicable executor, if any.
A synchronous call needs no executor. Keep context selection separate
from the lifetime of the runtime.

- On entry to a supported execution context, select its actual workspace.
  When a nested call or region override ends, restore the previous context.
  A resumed task must use its own context even on another worker.
- A receiver or argument can live on a different stack. Forward its
  resolved binding. Thread-local state cannot identify the home of an
  arbitrary address or grant growth authority.
- Preserve the [native scope guard](#automatic-native-scope-management)
  on every visit. Local cleanup and cursor restoration still happen at
  the native boundary. Each call has its own storage lifetime
  within the shared environment.
- Only the startup owner shuts down the environment, after its dependent
  values and calls have finished. Follow the [shutdown rules](#concurrency-suspension-and-shutdown).
  Direct async application exports are excluded.

The process has one startup owner. A second boot, including after shutdown,
is fatal. A foreign thread gets a private datastack on its first workspace
request, using the startup capacity. It releases that stack at thread exit.
A task instead selects its own stable workspace on each callback. Nested
calls restore the previous selection. Executor creation is lazy.

The host must join its own threads and finish its local values and consuming
handles before explicit shutdown. Shutdown drains outstanding runtime-managed
execution and cleanup before releasing the startup stack. Corbo program exit
keeps its existing process termination rule. Independent storage still
requires explicit release. The low-level SDK can continue to own isolated
workspaces for explicit attachment and tests.

### C++17 runtime interface

**Existing.** The [installed header](../stdlib/native/runtime/include/corbo/runtime.hpp)
defines the owning runtime and the non-owning attachment. The compiler
supplies an attachment named `runtime` in each `@c++` block. An independent
C++ host can open its own instance. A synchronous host needs no executor.

```cpp
#include <corbo/runtime.hpp>
#include <cstdint>

// Scalar aliases used only by the illustrative binding examples below.
namespace corbo {
using i64 = std::int64_t;
using usize = std::uint64_t;
}

void native_example() {
    corbo::Runtime owner(1 << 20);
    const auto runtime = owner.current();
    auto scratch = runtime.reserve(64, 8);
    auto root = scratch.binding();
    (void)corbo_address_access(root.stack, root.address, 0, 8, 8);
}
```

A `Reservation` is a noncopyable owner of one physical root. A typed
C++ owner can use it for storage and perform typed finalization before
its members are destroyed. The `create<T>` factory forwards the current
attachment and the supplied arguments to that type's constructor.
No Corbo payload is moved. The [Vector wrapper](#a-vector-attached-to-an-existing-region) uses this factory.

Declare the runtime before the objects using it. End all outstanding host
uses, including execution handles and external wakers, before shutdown.
Drain the executor before closing storage. Closing a stack cannot replace
typed cleanup. The runtime has no list of C++ objects to walk.

### Attaching to a live Corbo environment

A caller entering a live environment uses the attached form. The owning
form above creates a standalone environment. Both can pass the same lightweight
call context to generated entry points. An attachment has no shutdown
operation. It neither creates nor closes stacks, starts workers, resets
a cursor, pins a value or extends a lifetime.

`Runtime::attach` copies the configuration, workspace and executor
pointers and the active region size in bytes. Zero indicates the absence
of an explicit region setting. These fields form `corbo::Context`. The source
configuration and services must outlive the attachment. Configuration
alone cannot recover live objects. Pass the actual workspace for the
current invocation. A synchronous attachment never starts an executor.
For async entry points the environment must supply its live executor.
Refresh the context for a different workspace or executor. Generated code
uses the shared executor on demand. A separately compiled library can
obtain the current attachment directly through `corbo::runtime.current()`.

A call uses two independent locations. The workspace holds call-local
storage. The object's **home stack** holds its bytes. They can differ.
Each incoming object supplies its own home stack. This avoids passing a
list of every datastack or searching for the one containing a pointer.

**Existing transport.** Pass `runtime` by value or pass
`&runtime.context` to a synchronous C++ callback accepting `const void*`.
`corbo::Runtime::attach(address)` reads this exact context layout under
the caller's unchecked responsibility. The context must still be alive.
A vector address cannot identify the invocation or active workspace.
[Direct vector access](#accessing-a-vector-without-attaching-a-runtime)
needs no such attachment when the caller has prepared the access.

## Address records and their cost

### One allocation, three intervals

**Problem.** The reserved bytes, the bytes containing initialized values
and the bytes available to an operation can have different boundaries.
Destruction introduces a fourth question, how far the stack can rewind.

**Existing.** Suppose a stack with a suitably aligned base has its cursor
at byte 101. Reserve 24 usable bytes aligned to 8, followed by an 8-byte
forbidden tail. The following numbers are stack-relative offsets.

```text
101       104        112        120        128       136
 | padding |----------- usable -------------|-- tail --|
 |         |          |-- field --|         |          |
 rewind    start                            end        top
```

- A whole value can address `[104, 128)`. The final eight charged bytes are
  outside the addressable interval.
- A field at offset 8 with size 8 gets `[112, 120)`. A further selection is
  relative to that field. Deriving it cannot restore the rest of the parent.
- If this allocation backs a sequence with two initialized 8-byte items,
  the initialized prefix is `[104, 120)`. A third item may be constructed
  only through the original growth authority. A view of the same prefix
  need not possess it.
- Releasing the whole reservation retires `[101, 136)`. Rewinding to 104
  would leak the padding. Stopping at 128 would lose the tail charge.
  If younger storage survives, the runtime defers reclamation of this
  interval until the dead suffix reaches it. No surviving payload moves.

This is why a pointer, a bounded view and a releasable root are different
even when all three start at the same numerical address. See
[memory allocation](MEMORY_ALLOCATION.md) and the
[ABI 5 implementation](../stdlib/native/runtime/src/memory.cpp).

### CorboAddress

**Existing.** [runtime.h](../stdlib/native/runtime/include/corbo/runtime.h)
uses seven 64-bit words. The spelling below follows the C++ field layout.

```cpp
struct CorboAddress {
    uint64_t stack, slot, start, end, alignment, rewind, top;
};
```

| Field | What it records | Why it exists and what a smaller form must preserve |
| --- | --- | --- |
| `stack` | Numeric storage identity | Equal offsets can refer to unrelated stacks. ABI 5 also distinguishes immutable static storage from a dynamic stack. A home pointer locates a stack, while this ID identifies the address's originating storage. |
| `slot` | Reservation identity on a stack | Components, growth limits and pins are keyed by identity. Reusing the same bytes does not revive an old value. For immutable static spans ABI 5 uses this word for the base pointer. |
| `start` | First authorized byte | Offsets are relative to the selected storage base. Derivation may advance this boundary. A resolved pointer can replace it only for operations that no longer need the offset. |
| `end` | Exclusive upper bound | Limits access to the selected interval. The size of an element cannot recover the length of a narrowed sequence. Empty ranges have equal bounds. |
| `alignment` | Alignment of this position | Typed access checks actual address alignment. Exported links also use alignment. A known type can supply a required alignment but cannot establish that an arbitrary pointer meets it. |
| `rewind` | Cursor before padding | Used for release and by **current** address validation to detect deferred dead intervals. It cannot simply be deleted from every read path today. |
| `top` | Charged upper cursor for a whole reservation | Includes padding effects, the tail and any minimum charge for identity. A narrowed derivation clears this value. An exact whole-extent derivation can preserve it. Only a designated release operation may retire a root. |

The runtime does not maintain a registry of all ordinary live slots.
The identity fields cannot reliably diagnose every stale native pointer.
Discard foreign access on removal, release or the end of the agreed call,
even if the next allocation reuses the address.

### CorboBinding, Ref and Mapped

**Problem.** A method can execute on stack A while its receiver is on B.
The method may accept a literal instead of an allocated scalar. A single
compiler operand must handle both situations. The C++ side accessing an
existing vector has a narrower job.

```cpp
// Existing native transport, 64 bytes.
struct CorboBinding {
    CorboStack* stack;
    CorboAddress address;
};

// Existing private corbo_generated::Ref, 88 bytes.
struct Ref {
    CorboAddress address{};
    uint64_t bits = 0;
    bool immediate = false;
    unsigned char* data = nullptr;
    CorboStack* home = nullptr;
};

// Proposed baseline mapping, 72 bytes.
template<class T>
struct Mapped {
    unsigned char* data;
    CorboBinding storage;
};
```

The declaration sketches above are for comparison. Use the actual runtime
header and the mapping definition below when compiling examples.

| Record | Byte offsets on the measured target | Purpose |
| --- | --- | --- |
| `CorboBinding` | `stack` 0, `address` 8 | Locate the actual storage service and retain the precise span across workspaces. |
| `Ref` | `address` 0, `bits` 56, `immediate` 64, padding 65–71, `data` 72, `home` 80 | Carry a constant's bits or a stored operand. The cached pointer preserves address derivation for generated accesses. A missing home can use the current stack where the calling convention allows. |
| `Mapped<T>` | `data` 0, `storage` 8 | Drop the immediate form for stored objects. Keep the existing pointer and its matching binding. `T` identifies the interface at compile time. |

**Measured.** On the tested 64-bit macOS C++17 target the pointer size is
8. `CorboAddress` is 56 bytes. The earlier prototype `Vector<Sample>` held
one `Ref` and occupied 88 bytes. The current `VectorAccess<T>` holds a single 64-byte `CorboBinding` on that target. The actual Corbo descriptor remains 16
bytes, and each `Sample` occupies 12 bytes. A thousand samples occupy
12,000 bytes of initialized element storage. No mapping record is inserted
between items. There is no 72-byte fee for every element.

`sizeof` describes materialized objects. It does not measure stack traffic,
instructions, register pressure or the cost of a call after inlining.
[compiler-support.hpp](../stdlib/native/compiler-support.hpp) currently
uses `Ref` internally. Exposing its layout as a public ABI would couple all
host programs to incidental backend choices.

## Choosing the smallest sufficient representation

**Proposed, pending review.** First reduce what crosses a call or stays in
a wrapper. Keep the authoritative reservation record where the existing
memory plan and runtime need it. Changing ABI 5 is a separate decision.
The sizes below are targets for the measured 64-bit platform.

| Operation | Candidate transport | Information that must remain available |
| --- | --- | --- |
| Supply an independent scalar to the host | Value of the target scalar width | The representation and conversion chosen by the integration |
| Access one already prepared, compatible C++ object | `T*` or `const T*`, 8 bytes | An established C++ lifetime, live initialized storage, correct access mode and the enclosing access interval |
| Traverse an already accessible byte range | Base pointer and byte count, 16 bytes | Exact authorized extent, no growth or release authority |
| Use an attached vector with a stable existing binding | Descriptor pointer and binding pointer, 16 bytes | A longer-lived binding, current descriptor and region operations |
| Pass an element to an operation needing its complete binding | Baseline `Mapped<T>`, 72 bytes | Exact pointer, home stack, slot, bounds and derivation |
| Handle constants and stored values in executable IR | Current private `Ref`, 88 bytes | The selected operand form, including immediates |
| Retire a reservation | Existing owning plan and root binding | Finalization order, true reservation identity, original cursor interval and attached storage |

### Pointer and span candidates

**Problem.** For a 12-byte sample, passing a complete `CorboAddress`
can involve more metadata than the sample itself. Yet a pointer to the
first field can have the same numerical address as the whole sample.
The pointer alone cannot distinguish their authorized extents.

```cpp
// Candidate forms for a prepared access, never a release token.
template<class T>
struct ObjectAccess {
    T* data;
};

struct ByteSpan {
    const unsigned char* first;
    std::uint64_t bytes;
};
```

A known-size access can use a pointer only after the caller has resolved
the correct component and the runtime has made the requested span
accessible. Use a const-qualified element for read access. For raw Corbo
bytes without a live C++ `T`, use byte access and the target's encoding.
A non-null virtual pointer alone does not establish either condition.

A dynamic range also needs its extent. A base and byte count encode the
same half-open interval as a first and exclusive end address. The count
avoids subtracting unrelated native pointers. Check offset and width
before forming a derived pointer. An empty span permits no element access.
Do not turn unused capacity into readable bytes, recover a parent from a
child, infer uniqueness from pointer inequality or reconstruct a release
token from a pointer.

### Accessing a vector without attaching a runtime

**Approved.** C++ can operate on an existing, accessible descriptor
and initialized elements without first attaching a `Runtime` object.
The caller supplies the address of the live `data` descriptor. It can
also pass the authorized region size in bytes so C++ can calculate
capacity. Keep the two-word Corbo layout unchanged. The size excludes
the forbidden tail and respects the selected bounds. For a narrowed
range it cannot grant access to the rest of the original region.

**Proposed interface.** `corbo::Vector<T>::attach(descriptor, region_bytes)`
can give a native caller this direct access. The compact wrapper would
hold a descriptor pointer and a byte count. Each access uses the
descriptor's current length. The backing address refers to the same
elements that Corbo uses. The wrapper neither owns nor extends their
storage. Only access prepared spans under the agreed layout and access
contract. No runtime pointer is needed in each vector.

| Operation | What the caller needs |
| --- | --- |
| Read length | Accessible live descriptor |
| Read or update an existing item | Current count, compatible element layout, authorized and already accessible item bytes |
| Calculate capacity | Authorized byte extent and the actual element stride |
| Append or remove an item | The position binding for the descriptor, growth or shrink operations, any required page commitment and typed cleanup |
| Create a new Corbo vector | A placement for its descriptor and backing region in the relevant Corbo memory plan |

A pointer and a byte count cannot publish a new initialized prefix.
Use the field's existing binding for operations that need it. Keep the
growth limit, count and initialized bytes consistent. An overflow guard
can catch a page fault, but a forbidden tail can share a page with
usable bytes. Preserve the runtime's exact bounds and capacity checks.

**Implemented.** `Vector<T>::attach(CorboBinding)` accepts the descriptor
binding by value. It works without a runtime object and uses the binding's
home for native ABI calls. The raw pointer overload above remains a proposal.

### Compact vector candidate

**Problem.** A vector never acts as an immediate literal. Keeping `bits`,
`immediate` and their padding buys nothing in an attached vector. But
the address of its descriptor alone cannot identify its region lease.
The length can change between calls, including calls made by Corbo.

```cpp
// Proposed only. Both fields designate storage supplied by the caller.
struct CompactVectorCandidate {
    unsigned char* descriptor;
    const CorboBinding* binding;
};
```

Here `descriptor` points at the live 16-byte `data` field. `binding`
points at the descriptor's binding, not a cached span of initialized
items. Obtain the latest backing bounds through that descriptor when the
operation needs them. Never cache a second mutable length or growth limit.

**Lifetime constraint.** This form works only when someone already holds
a stable, correctly scoped binding. The implemented attachment takes `CorboBinding`
**by value**. Saving the address of that parameter, a local `Ref`, a
temporary import result or a record in a movable container would leave a
dangling pointer. A `Ref` is not layout-compatible with a `CorboBinding`.
The presence of the same fields somewhere inside it does not permit a cast.

For a short synchronous call, the bridge could supply an existing binding
for that call's duration. A longer-lived host object requires its own
valid storage contract. Until such a source is identified, retain the
self-contained baseline or request a fresh mapping at each callback.
Allocating a binding just to shrink the wrapper moves the cost elsewhere.
Introducing a global pointer table would also add registration, lookup
and invalidation work. Neither approach is approved.

### When to keep the full record

**Decision procedure for a future implementation.**

1. Determine the operation and its actual lifetime at the boundary.
   The same object can need a pointer for reading and a full binding for
   a later call. Preserve the authoritative binding across those operations.
2. Keep the exact binding when the operation will derive a region, use a
   component link, prepare a write, carry an input into a result or transfer
   work across a suspension. A smaller transport is possible only if the
   missing information is already supplied by the enclosing operation.
3. For an isolated, prepared access, choose the smallest form whose
   preconditions are established. Preserve constness, bounds, alignment,
   address derivation and the selected storage home. Do not recover the
   metadata by replaying ownership analysis.
4. Keep release on the owning path. An address into a vector and a
   reservation of identical byte size have different cleanup obligations.
5. Compare complete costs before adopting a form. Measure the wrapper,
   backing metadata retained elsewhere, actual loads, copies, lookups,
   locking and allocations. An extra indirection can cost more than an
   inlined by-value argument.

### ABI changes require a separate proof

A future access-only record could omit `top` if the original release
interval stays available to the owning path. Removing `rewind` also
requires a replacement for the existing deferred-interval check. Omitting
`stack` requires preserving static-span handling and foreign-stack
rejection. Omitting `slot` affects region growth, component lookup, pins
and reuse. Knowing `alignof(T)` cannot recover alignment metadata for
an arbitrary narrowed byte range.

Do not change the public C record in place. A different binary layout
would require an explicit ABI decision, matching declarations on both
sides, a compatibility strategy, and tests for every affected consumer.
A compact C++ adapter that leaves the C boundary unchanged can be
evaluated independently.

## Independent allocation identities

**Implemented.** A native caller may keep an identity after the Corbo
scope that handed it over has ended. The source variable and the target
have different lifetimes. Saving a pointer to the source variable would
leave C++ reading discarded stack bytes. Saving a payload pointer would
bypass the check for explicit release and slot reuse.

Corbo passes the address of a [WeakHandler](STORAGE.md#independently-destructible-targets)
descriptor during the native call. C++ loads a `corbo::StaticAddress<T>`
by value during that call. Only this two-word identity may be retained.
The load copies no T. Both words are private and const. Copy construction
is allowed. Field arithmetic and reassignment are unavailable through the
typed interface. The low-level C ABI exposes const words for transport.
The generated pointer for the descriptor is `const void* const`.

```cpp
// descriptor points to the live Corbo descriptor during this call.
struct Item;
const auto id = corbo::StaticAddress<Item>::load(descriptor);
const auto binding = corbo::resolve(id);
if (binding.stack) {
    // Use this bounded binding only while the target remains acquired.
}
// When all accesses have ended, either side can release this allocation.
const bool released = corbo::free(id);
```

A Corbo factory can transfer a fresh handler's existing identity with
`unchecked { return h.into_static(); }`. The consuming method ends the
handler. The C++ caller receives the same `StaticAddress<T>` and may use
it with other synchronous exports until explicitly freeing the target.

On release, the runtime makes the identity unavailable, runs the target's
generated cleanup and reclaims its segment. A later allocation can reuse the
slot with a new generation. Stale resolution returns an empty binding and
stale release returns false. Ordinary descriptor destruction never requests
release. Both sides must use the same runtime instance and agree on T.
The descriptor has no runtime type tag. Native code must not forge a key,
cast away const or use a saved binding after release.

Lookup does not pin the target. For concurrent use, hold the same mutex
from before resolution through the last access and restitution, and take
that mutex for release too. The table lock protects only the dictionary
operation. See [Stage 132](../docs/stages/132-independent-storage.md)
and the [native client](../stdlib/tests/weak_handler.crb).

## Mapping an address

**Problem.** A host callback needs a native pointer to access the value and
enough context to enter compiled code without rescanning the datastack.
Using the call workspace as the receiver's home can target the wrong bytes.

**Proposed baseline.** The binding passes an address together with the existing
`CorboBinding`. A generated type tag distinguishes interfaces without
adding anything to the object. This is native call metadata. There is
no second object in the host and no allocation for a mapping.

```cpp
namespace corbo {
template<class T>
struct Mapped {
    unsigned char* data;
    CorboBinding storage;
};

// Input is the exact live binding supplied by Corbo for this operation.
template<class T>
Mapped<T> map(CorboBinding storage) noexcept {
    const auto& a = storage.address;
    auto* p = corbo_address_pointer(
        storage.stack, a, 0, a.end - a.start, a.alignment);
    return {static_cast<unsigned char*>(p), storage};
}
}
```

When generated code already has both the native address and the binding,
forward them directly. `map` illustrates the binding-only case. This uses
the existing [address primitives](../stdlib/native/runtime/src/memory.cpp).
Pointer resolution alone commits no payload pages. Reading and writing
still go through the ordinary planned access operations for the actual
span. A pointer into immutable storage never grants write access.

The reverse call forwards the **same address**, home stack and bounds to
the generated entry. It can supply the existing backend's native operand
directly. A `Mapped<T>` must always describe one coherent position. C++
must not mix a pointer from one value with metadata from another.
No host lookup or ownership check repairs such a mismatch.

A raw pointer alone does not determine the allowed interval. For example,
an array and its first item can start at the same byte. Use the actual
selected binding, including narrowed bounds. Follow existing component
and region bindings for non-inline data. The current ABI's
`corbo_address_export` and `corbo_address_import` concern explicitly
registered links. Do not register every object or search those links on
every host callback. A pointer-only calling convention is still open.

### Example integration

Consider a Corbo `Job` with three fields. The example uses `progress: f32`
at offset 0, `id: u64` at offset 8 and `pending: i64` at offset 16.
The host can read progress directly. To acknowledge completed work it
calls a Corbo method on the same job.

```cpp
#include <cstring>

namespace jobs {
static_assert(sizeof(float) == 4);
struct JobTag;
using JobAddress = corbo::Mapped<JobTag>;

inline float read_progress(const JobAddress& job) noexcept {
    const auto& b = job.storage;
    const void* bytes = corbo_address_read(b.stack, b.address, 0, 4, 4);
    float progress;
    std::memcpy(&progress, bytes, sizeof(progress));
    return progress;
}

// Proposed generated function. The body invokes the compiled Corbo method.
void acknowledge(corbo::Attachment caller, const JobAddress& job,
                 corbo::i64 amount) noexcept;
}
```

The host reads a snapshot of progress without copying the entire job.
The proposed `acknowledge` binding uses `job.data` as the native receiver
address and `job.storage` as its storage context. Call-local storage comes
from `caller.context.workspace`. The number of completed items crosses as
an independent scalar.

```cpp
// Application code, outside the Corbo runtime.
void on_completed(corbo::Context context, const jobs::JobAddress& job) {
    auto runtime = corbo::Runtime::attach(context);
    jobs::acknowledge(runtime, job, 10);
}
```

The integration must end callbacks before the receiver is released. If a
stack later reuses the same bytes, an old mapping is invalid. The host
must respect synchronization and the active contract, including across
reentrant calls. Attachment alone grants no permission to run concurrently
or to call back on a suspended acquisition.

Direct `job->progress` would require a compatible live C++ object
at that address. Verify representation, field offsets, alignment, C++
object lifetime and aliasing before selecting that form. A cast or a
matching `sizeof` alone cannot establish those properties. The initial
proposal therefore uses a byte address plus generated accessors.

## Type representation

| Corbo | Proposed C++ surface | Physical representation |
| --- | --- | --- |
| Integer and float values | Fixed-width aliases, `float`, `double` | Match the target's width and representation at generation time |
| `bool`, `char`, `()` | `bool`, `char32_t`, `void` for a unit return | One byte, four bytes and zero payload bytes respectively |
| `str` | `corbo::Str` | Existing bounded byte descriptor with immutable backing |
| `[T; N]`, tuples, structs | Typed access to a binding | Inline fields and elements at planned offsets and strides |
| `[T]`, `String`, `Vector<T>` | Native C++ operations on bound values | Descriptor in its slot, elements in their planned regions |
| Enums, `Option<T>`, `Result<T, E>` | Compatible native variant operations | Saved tag and active payload layout |
| Other std types | Native C++ counterparts | Shared concrete storage contract |
| Application types | Developer-defined C++ types | Explicit snapshots, mapped components or ABI-compatible in-place values |

A scalar passed by value is appropriate only where the contract permits an
independent value. When a call acts on the caller's scalar storage, pass its
binding. A C++ wrapper's `sizeof` never determines a Corbo payload's size.
Use the [target layout](../docs/stages/42-memory-layouts.md), including
zero-size identity, padding and alignment. Never reinterpret an STL object
as a Corbo object. A native C++ template can implement its own operations.
Calling a compiled Corbo generic still requires an exported specialization.

### Which kind of equivalence is required?

**Problem.** The expression “same type in C++” can refer to three different
agreements. Confusing them is a source of invalid casts and double cleanup.

| Form | Example | What must agree |
| --- | --- | --- |
| Snapshot | Convert a Corbo sample into a row for a report | Units, field meanings and value conversions. The destination can have a completely different layout. |
| Attached interface | A C++ vector operating on a Corbo field | The descriptor contract, its live binding, valid operations and the lifetime of the data. The C++ wrapper's size is irrelevant to the field's layout. |
| In-place element | C++ constructs a sample inside a Corbo vector | All stored field encodings, offsets, size, stride, alignment, initialization and the complete cleanup contract. |

**Approved.** The developer chooses the form for each field. A C++ report
can combine a converted timestamp, a copied count and an attached vector.
The report's own layout can differ from Corbo's. Only the elements it
constructs in shared storage must match the in-place element contract.

### Scalars, fields and fixed arrays

**Problem.** Equal names do not establish equal binary representation.
An independent number can cross by value. Passing a value to an operation
that writes through the original position must preserve that position.

**Existing target facts.** The current target uses 64-bit addresses. The
[layout table](../docs/stages/42-memory-layouts.md) defines the scalar widths.
`char` occupies four bytes. A native `char` generally represents a single
byte. Unit carries zero payload bytes even though C++ gives an empty
class a nonzero size. A physical reservation for a zero-size value can
still carry an identity.

**Proposed checks.** Compare width, signedness, byte order, floating-point
format, Boolean encoding and alignment where relevant. Check the actual
field offsets and the padded item stride, including for nested fields.
Emit target constants from the saved concrete layout. Reject unsupported
matches at build time. Do not recover the ABI by asking what the host's
default compiler did for an unrelated C++ declaration.

For [fixed arrays](../docs/stages/125-fixed-arrays.md), the element count
is part of the type. All items are initialized. Repeated construction has
one initialization per item. A fixed array has no growable tail. Derive
element `i` from its authorized base and checked `i × stride`. The same
formula does not authorize access through a masked position or turn a
narrow selection into a whole-array capability.

### Text, regions and partial access

**Problem.** Several values can have the same descriptor width and very
different operations. For example, a string literal, an initialized byte
sequence and an owned string can all expose a byte address and length.
Only some positions have authority to append.

**Approved constraints.**

- Treat `str` as bounded immutable bytes. Never assume a terminating zero
  or use `strlen` to recover the extent. Preserve embedded zeroes.
- Use the existing [`String` rules](../stdlib/src/string.crb) for UTF-8.
  A range uses byte offsets and preserves backing identity. Splitting a
  character in `range` is fatal. The recoverable `slice` operation keeps
  its own error contract. A narrower interval does not gain access to
  earlier bytes or spare capacity from its parent.
- A partial field selection may have holes. A single enclosing pointer
  and length cannot express permission to read disjoint fields. Supply
  operations for the selected components or their exact individual
  bindings. Do not flatten the selection into a larger accessible span.
- Resolve stored component and region bindings when present. A growth
  limit belongs to the original region. The machine address does not
  encode that limit. See [partial resources](PARTIAL_RESOURCES.md).

**Open.** Define the public native text API, including the lifetime of
externally supplied bytes, before exposing writable or retained text.

### Enums, tuples and generics

**Problem.** A native `std::variant` can arrange its tag and alternatives
differently from a Corbo enum. Even if two payloads fit the same bytes,
only one arm is live. Reading an inactive payload or finalizing both arms
can corrupt resources.

**Proposed.** Obtain tuple component offsets, discriminants, payload
locations and per-arm cleanup from the concrete Corbo layout and plan.
Expose tests and extraction for the active arm. Preserve an explicit
`Result` as a value, including any result-carried obligations.
A native template such as `Vector<Sample>` can be specialized in C++.
A binding to a generic Corbo function must identify the corresponding
compiled specialization and its callable contract. Names and arity alone
cannot distinguish all overloads or specializations.

### Optional binding for one owned root

For a concrete counter with an independent constructor and a mutable
increment operation, a developer could assemble this optional interface.
The three `detail` functions illustrate generated entry points. They do
not exist today.

```cpp
namespace jobs {
namespace detail {
    CorboAddress counter_new(corbo::Attachment, corbo::i64) noexcept;
    void counter_increment(corbo::Attachment, CorboAddress) noexcept;
    void counter_destroy(corbo::Attachment, CorboAddress) noexcept;
}

class Counter final {
    friend class corbo::Attachment;
    corbo::Attachment runtime_;
    CorboAddress root_;

    Counter(corbo::Attachment runtime, corbo::i64 initial) noexcept
        : runtime_(runtime), root_(detail::counter_new(runtime, initial)) {}

public:
    Counter(const Counter&) = delete;
    Counter& operator=(const Counter&) = delete;

    void increment() noexcept {
        detail::counter_increment(runtime_, root_);
    }

    ~Counter() noexcept {
        detail::counter_destroy(runtime_, root_);
    }
};
}
```

The example keeps the root on the instance's stack. The wrapper stores its
location, with no second counter payload. C++17 constructs the wrapper
directly in the destination. The generated constructor entry reserves all
planned storage before construction. The destroy entry runs typed cleanup
and releases the reservations exactly once. It must handle attached storage
and delayed reclamation through the existing primitives. No generic
`release` in the wrapper can replace that plan. This owning wrapper is
not the physical element representation of a counter in a vector.

## A vector attached to an existing region

**Problem.** A C++ copy of the descriptor can point to the right bytes and
still report the wrong length after Corbo appends. Writing only the count
can expose elements outside the runtime's initialized prefix. Allocating a
replacement buffer would invalidate existing positions. All three problems
are avoided by updating the original descriptor and its region together.

**Approved representation.** [Corbo Vector](../stdlib/src/collections.crb)
has one `data: [T]` field. Supply the live descriptor for
[direct access](#accessing-a-vector-without-attaching-a-runtime).
For operations involving the runtime, supply the actual binding of
that field, even when the vector is embedded in a larger object. C++
uses the same descriptor and backing region for every operation.

```text
Corbo data field (current 64-bit ABI)
  +0   exported backing address ─────► [ item 0 ][ item 1 ][ vacant ... ]
  +8   initialized item count = 2       └──── current ────┘
                                        └─────── growth limit ─────────┘
```

The two words occupy 16 bytes. The runtime keeps the current initialized
span and growth limit in the existing position binding. Only the count
and current span change on ordinary append and removal. The growth limit
excludes the forbidden tail. Capacity is the authorized byte extent divided
by the element stride, rounded down. C++ must not cache a separate length
or calculate capacity from a default region setting. Resolving a backing
address grants no additional growth authority.

### C++17 interface

**Implemented in [vector.hpp](../stdlib/native/runtime/include/corbo/vector.hpp).**
The same operations are available in `@c++` blocks and in standalone native
code that includes `<corbo/vector.hpp>` and links `corbo_runtime`.

```cpp
#include <corbo/vector.hpp>

void append(CorboBinding field) noexcept {
    auto values = corbo::Vector<int64_t>::attach(field);
    values.push(40);
    auto last = values.index(values.len() - 1);
    last.store(last.load() + 2);
}

void standalone() {
    corbo::Runtime runtime(1 << 20);
    auto values = runtime.create<corbo::Vector<int64_t>>(1024);
    append(values.binding());
    // len() == 1, index(0).load() == 42, capacity() == 128.
}
```

`attach` returns a `VectorAccess<T>` containing one `CorboBinding`. It
does not extend the lifetime of the descriptor or own the items. The
binding may be copied, including when a descriptor is embedded or its
backing lives on another stack. Always supply the actual `data` field.
For a whole Vector explicitly exported by `addrof` on a known stack,
the [Corbo example](../tests/support/native_vector.crb) imports that
16-byte, 8-aligned field at offset zero. An arbitrary pointer or the
current workspace alone cannot identify a foreign descriptor.

`runtime.create<corbo::Vector<T>>()` uses the active native block's
region byte budget. The explicit argument in the standalone example
sets the region budget in bytes, excluding the guard. Supplying no
budget when there is no configured region size is fatal. The owning
wrapper reserves the descriptor first and the region second, with
one cell of forbidden tail plus end alignment padding. It cannot be
copied. Its destructor calls `clear()` before the reservation destructors
retire the region and then the descriptor. Only the owner performs this
automatic cleanup. Destroying a temporary attachment leaves all items live.

### Operations and lifetime

Generated sequence operations and C++ vectors share
[the descriptor operations](../stdlib/native/runtime/include/corbo/sequence.hpp).

- `len()` and `is_empty()` read the live count. `capacity()` reads the
  actual growth limit or the narrowed extent if there is no growth grant.
  A scope's default region budget never changes an existing capacity.
- `index(i)` checks the initialized prefix and maps one bounded slot.
  Fixed-width integers, `bool`, `float` and `double` use `load()` and
  `store(value)` on bytes. This avoids claiming a native C++ object was
  constructed in storage initialized by Corbo.
- `push(args...)` prepares the adjacent slot, invokes the typed constructor
  there and publishes bounds and count only after construction. A failed
  capacity check is fatal. No reallocation moves earlier elements.
- `drop_last()` requires a nonempty growable vector. It runs typed cleanup
  before shrinking the initialized bounds and writing the new length, which
  it returns. Shrink retires the item's nested regions. `clear()` repeats
  this operation in reverse order. Outstanding accesses must end before
  removal. Publication assumes exclusive access and provides no synchronization.

For `Vector<corbo::String>` the element adapter takes UTF-8 bytes and
an explicit capacity in bytes for that item's region. Use a sized
`std::string_view` for data containing zeroes. A C string argument must
be terminated. The unchecked caller supplies valid UTF-8. Each push
copies bytes into a fresh slot-owned region on the backing stack.
Indexing returns a `std::string_view` valid until the item is modified
or removed. `corbo::String` here identifies the std layout for this
adapter. It does not expose a standalone String constructor.

```cpp
auto words = runtime.create<corbo::Vector<corbo::String>>(4096);
words.push(std::string_view("a\0b", 3), 1024);
auto size = words.index(0).size(); // 3
```

### Matching a user-defined element

Provide `VectorItem<T>` only for a verified concrete layout. The
constructor accepts the arguments of the supported Corbo constructor
and initializes the final slot. A mapping may expose selected fields.
The following type represents a single inline u64 field.

```cpp
struct Counter {};

template<> struct corbo::VectorItem<Counter> {
    static constexpr uint64_t stride = 8, alignment = 8;

    static auto map(CorboBinding slot) noexcept {
        return corbo::VectorItem<uint64_t>::map(slot);
    }

    static void construct(CorboBinding slot, uint64_t initial) noexcept {
        map(slot).store(initial);
    }

    static void destroy(CorboBinding) noexcept {} // No cleanup for this type.
};
```

Use the concrete Corbo `T::ALIGN` and `max(1, T::SIZE)` stride including
padding. The C++ tag's size has no bearing on the stored representation.
Each adapter must preserve the constructor, required effects, cleanup and
storage layout of the type it implements. Run nontrivial cleanup in
`destroy` exactly once, while the slot and its children are still live.
Never install an independent local destructor for a published item.
The [runtime tests](../stdlib/native/runtime/tests/runtime.cpp) use a
two-argument constructor, check that cleanup sees the live value and
verify the order after removal, reuse and scope exit. Automatic adapter
generation for arbitrary Corbo types remains outside this interface.

## Embedded Corbo in a C++ host

**Approved syntax. Implementation pending.** Corboc recognizes two markers
in a C++ source file at build time. An explicit signature replaces the
earlier zone and variable context designs. Ordinary C++ scope rules apply.

| Marker | Meaning |
| --- | --- |
| `CORBO_INVOKE(name, R"corbo(...)corbo")` | Compile a named Corbo callable with an explicit signature and call it here. |
| `CORBO_IMPORT("simulation::combat")` | Explicitly select a package root or module by its logical name and expose its public functions through generated bindings. |

### Named invocation with an explicit signature

Assume the host has [booted the shared runtime](#shared-startup).

```cpp
void update() {
    int64_t initial = 100;
    auto health = corbo::runtime.create<int64_t>(initial);
    auto damage = corbo::runtime.create<int64_t>(25);

    CORBO_INVOKE(apply_damage, R"corbo(
        (health: i64, damage: read i64) {
            health -= damage;

            if health < 0 {
                health = 0;
            }
        }
    )corbo");

    std::cout << health.load() << std::endl;
}
```

The example prints 75. Creating `health` explicitly copies the native
value into Corbo storage. The C++ variable `initial` still contains 100.
The invocation operates on the original positions of `health` and `damage`.
It performs no implicit copy or write-back to a native local.

**Signature.** The first argument supplies the function name. After any
leading imports, the raw string supplies the parameter list, ordinary
Corbo result type and relationship clauses where applicable, and the
body. Write `()` for zero arguments. A body alone is invalid. No local
C++ variable is implicitly captured. Corboc compiles the example as the
equivalent of `fn apply_damage(health: i64, damage: read i64) { ... }`.
The usual rules for a function returning no value apply.

**Name resolution.** Corboc registers the parameters through ordinary
Corbo symbol and type resolution. It emits a call using their names in
signature order at the original invocation site. For the example the
call is equivalent to the following, with illustrative internal naming.

```cpp
corbo_generated::apply_damage(health, damage);
```

The C++ compiler resolves each argument in its lexical scope and checks
compatibility with the typed binding. A wrapper passed into the enclosing
C++ function works just like one created locally. Corboc needs no C++
variable table or type deduction. An undeclared Corbo name is a Corbo
diagnostic. A missing or incompatible C++ argument is a native compilation
error. Preserve the invocation name and original file, line and column
so the developer can locate either failure.

**Storage boundary.** Accept only compatible typed values backed by live
Corbo runtime storage. A raw pointer, ordinary native scalar or arbitrary
host container cannot satisfy a generated parameter. The binding forwards
the actual home stack and bounded address of each selected position.
A vector keeps its existing descriptor and region. No runtime name lookup
is needed. The host must honor the callable's access, cleanup and
restitution obligations. The explicit signature changes neither the
[execution context](#attaching-to-a-live-corbo-environment) nor the
lifetime of the supplied storage.

### Explicit package and module imports

**Approved.** All local Corbo source belongs to the current package.
The host must explicitly import each package root or module it uses,
including local modules. Package membership alone exposes nothing to
the C++ translation unit. Importing the root does not implicitly import
every child module.

Use the [ordinary package graph and module rules](../docs/stages/54-package-driver.md#source-loading-and-scopes).
The argument to `CORBO_IMPORT` is a logical name. Source paths and
filenames do not select namespaces. The manifest declares external
dependencies and their locations. The same visibility rules apply to
local and external imports. Loading transitive dependencies for compilation
does not implicitly import them into the host.

For a package named `simulation` with a dependency named `physics`:

| Declaration at C++ file scope | Public functions available to the host |
| --- | --- |
| `CORBO_IMPORT("simulation")` | Functions in the current package root, including those in `src/player.crb`. |
| `CORBO_IMPORT("simulation::combat")` | Functions in the local module shared by `src/combat/damage.crb` and `src/combat/health.crb`. |
| `CORBO_IMPORT("physics")` | Functions in the root of the declared dependency. |
| `CORBO_IMPORT("physics::collision")` | Functions in the dependency's `collision` module. |

For example, `src/combat/damage.crb` can declare the following public function.

```corbo
pub fn apply_damage(health: i64, damage: read i64) {
    health -= damage;

    if health < 0 {
        health = 0;
    }
}
```

An import at file scope supports both direct C++ calls and calls from a
named embedded block. The following example makes two calls deliberately.

```cpp
#include <corbo/boot.hpp>

CORBO_IMPORT("simulation::combat")

void update() {
    auto health = corbo::runtime.create<int64_t>(100);
    auto damage = corbo::runtime.create<int64_t>(25);

    simulation::combat::apply_damage(health, damage);

    CORBO_INVOKE(second_hit, R"corbo(
        use simulation::combat::apply_damage;

        (health: i64, damage: read i64) {
            apply_damage(health, damage);
        }
    )corbo");
}
```

The direct call leaves 75 in `health`. The embedded call leaves 50.
The import makes the module available at build time. It does not execute
the module as a program or expose private functions. Resolve dependencies
and visibility through the ordinary Corbo package and symbol machinery.
The leading `use` in the embedded example belongs to that invocation's
compilation unit. In the [existing grammar](../compiler/src/corbo.ebnf)
imports are package instructions. Keep them outside the generated function
body and preserve their original source locations.

### Build and verification

Recognize the markers directly in host source. Ignore marker text in
comments and unrelated string literals. Preserve ordinary C++ code and
pass the raw string contents to the Corbo frontend. Transform the host
source only in the build output. Compile the named callables and imports through the
[shared pipeline](../docs/stages/README.md). Generate calls using the
[same binding machinery](#calling-compiled-corbo-functions), then compile
and link the transformed C++ with the matching runtime. An invocation in
a loop executes on each visit. It never interprets or recompiles the
string at runtime. Errors in imported files point to their own sources.

The SDK supports [typed vectors](#a-vector-attached-to-an-existing-region)
and [synchronous callable bindings](../docs/stages/134-extern.md).
`CORBO_IMPORT` and `CORBO_INVOKE` remain proposed source processing.
The callable API below governs which declarations they may expose.

## Explicit synchronous exports

**Approved.** This section supersedes earlier examples of application bindings,
including implicit public exports, scalar arguments and scalar snapshots.
The only exposed declarations are synchronous `extern pub fn` functions and
methods. A method takes its receiver first. Visibility alone never opts a
callable into native linkage. Constructors and asynchronous functions stay
behind ordinary synchronous Corbo functions.

* Every C++ input, including a receiver or a scalar, comes from `!auto`
  storage. Pass a typed `StaticAddress<T>`. The binding resolves the allocation
  identity and generation before calling the compiled body with its original
  storage. The signature in Corbo describes T and its ordinary access contract.
  Host pointers, raw integers and scoped addresses cannot substitute for a key.
* A procedure returns nothing. A value result must explicitly be
  `StaticAddress<T>` or `Address<T>`. There is no implicit allocation of a
  result. An independent key hands off responsibility for freeing the target.
  Either realm can free it through the same runtime.
* An ordinary address exports temporary access to an existing value with a
  declared source. Its storage must outlive the invocation. The host cannot
  free it, change its address, retain it beyond the permitted interval or
  mutate through a read contract. The host respects exclusivity and lifetime
  by convention. There is no foreign restitution callback or runtime owner
  tracking. Returning an address of call-local storage remains invalid.
* The host and the generated functions use the same booted runtime. Source
  embedding and import markers are separate from compiled callable exports.

## Calling compiled Corbo functions

**Problem.** A host can receive a completion notification between two
Corbo invocations. It has the address of a job but does not know the
internal function number, local stack layout or where a result will land.
Changing a field directly would bypass the job's completion logic.

**Approved direction.** Use classical native bindings for application
logic. The integration translates host types and events. The binding
selects a concrete compiled callable. Neither layer reruns Corbo analysis.
A plain C++ executable must be able to use the same binding as a library.

**Implemented call sequence.**

1. The host boots once and supplies typed keys to a generated C++17
   function. Methods are static entries on opaque type tags. An instance
   method takes the receiver key first.
2. Resolve each generation in the shared registry. A stale input is fatal
   before user code executes. Keep every argument's own stack and bounds.
3. Select the active workspace, reserve result and required attached storage
   according to the saved execution plan and call the existing invocation
   adapter once. There is no generated application `main` in a library.
4. For a temporary result, recover the original bounded binding while the
   returned descriptor still exists. For an independent result, copy the
   two immutable identity words. Neither operation copies the payload.
5. Release call reservations in reverse order and restore the interrupted
   workspace. Corbo runs its ordinary planned cleanup. C++ must stop using
   a view before any conflicting access or release of its source.

See the [build example and supported signatures](../docs/stages/134-extern.md).
The caller may read a scalar through `Address<T>::load()`. Its `data()`
returns a const pointer. Neither operation grants release authority.

## Ownership and cleanup

### Who has to do what?

**Problem.** C++ can copy a wrapper, store an alias, reenter Corbo or
destroy objects in a different order. A syntactically valid C++ call can
therefore violate a Corbo contract. Duplicating ownership validation
would add work and still could not account for arbitrary foreign aliases.

**Approved boundary.** Foreign code is responsible for respecting the
[declared contracts](RETURN_CONTRACTS.md). Generated operations still
execute the validated effects. In particular, ending access and releasing
the underlying allocation are different actions.

| Contract or operation | Consequence at a C++ boundary |
| --- | --- |
| Temporary acquisition | Honor exclusive access for the agreed interval. Let the selected continuation restitute the original position when the obligation ends. |
| `read` | No mutation through any alias during the read restriction. C++ `const` on one access path is insufficient to establish this. |
| `retain` | Definitive acquisition with no restitution. The caller cannot keep using or destroying the transferred value through its former binding. |
| `scope` | Do not keep an address or an object carrying it beyond its permitted scope. Attaching a runtime does not extend that scope. |
| `send` | Respect transfer eligibility for the actual captured or stored values. It supplies no mutual exclusion. |
| `from` | The result may be or carry the declared inputs. Keep the appropriate storage alive. A fully independent result is also possible. |
| `leaves` | While the selected part is held, respect the remaining available positions. An element access cannot destroy the vector item or permit overlapping acquisition. |
| `inherits` | The result has a new identity and carries the input's existing constraints. Ending one holder does not remove another holder's constraint. |
| `drops` and `required` | A consuming method ends the receiver. Preserve the required action before destruction and finalize an unused result once. A required call needing arguments cannot be invented by the adapter. |

A non-owning C++ object that exposes an existing vector does not acquire
the right to destroy its region. Conversely, a wrapper responsible for
a fresh result must execute that result's typed cleanup before release.
Blind copying of an owning wrapper would schedule cleanup twice.
Relocating the wrapper is distinct from relocating the live payload.

### One return type, two different continuations

```corbo
fn choose(fresh: bool, old: Item) Item
    from old {
    if fresh {
        return Item::new(1);
    }
    return old;
}
```

If the caller discards the result on the first path, it must clean the new
item. On the second path it must restore access to `old` and leave final
destruction to its owner. The signature permits both. Pointer comparison,
a copy of the input condition and an ownership bit carried on each object
are all inappropriate ways to choose the action.

**Existing.** The [backend's continuation mechanism](../docs/stages/128-backend-boundary.md)
already distinguishes such exits for compiled Corbo callers.
**Open.** Decide how to expose the selected continuation at a foreign
boundary. Until the host can execute it unambiguously, that form of
export is unsupported. It must not be silently presented as an
unconditional C++ owning result.

### Out-of-order release

When the host destroys A while a younger B remains live, run A's required
actions and finalizer at its planned end of life. The allocator can delay
reclaiming A's bytes until it can retire a dead suffix. Delay of physical
reclamation never permits later use of A. Measure high-water consumption
when a host mixes long-lived and short-lived objects. Do not introduce
payload relocation, a hidden heap fallback or interior-hole reuse to
hide that cost. See [reclamation](../docs/stages/44-memory-reclamation.md).

## Memory scopes for unchecked and native blocks

**Approved.** The memory planner treats entry into `unchecked` and entry
into each `@c++` block as potential reclamation boundaries. A synchronous
C++ call runs within the calling native block's Corbo memory scope. The
same boundary covers further synchronous calls using that workspace.
The ordinary C++ call stack and host allocator retain their own rules.

**Why two boundaries?** Corbo code can prepare an address or a working
value inside `unchecked` and use it in two successive native blocks.
Finishing the first block must preserve that value. Waiting for the
outer scope to end before releasing every native temporary would keep
dead storage across the second call and across repeated invocations.

```corbo
fn update(value: i64) {
    unchecked {
        let p = addrof(value);
        @c++ {
            *static_cast<int64_t*>(${p}) += 1;
        }
        @c++ {
            *static_cast<int64_t*>(${p}) += 2;
        }
    }
}
```

Here `value` already lives in the caller. The acquisition backing `p`
lasts across both native blocks. Neither block requests temporary Corbo
storage. Both writes survive exit from `unchecked`. The two scalar writes
themselves require no Corbo allocation.

### What can be popped together?

A single rewind is safe when the contiguous suffix of the current
workspace belongs entirely to that scope and is dead after its exit
actions. The boundary applies on each execution of
the block. It never rewinds the contents of older values.

```text
workspace cursor grows to the right

caller          [ value ]
unchecked       [ value ][ shared work ]
first @c++      [ value ][ shared work ][ temp A | temp B ]
after first     [ value ][ shared work ]
second @c++     [ value ][ shared work ][ temp C ]
after second    [ value ][ shared work ]
after unchecked [ value ]
```

The diagram adds temporary Corbo allocations to illustrate the rule.
The outer work remains usable in both calls. The two inner reservations
can use the same bytes at different times. Neither may escape the block.

- A scalar appended to an existing vector occupies a slot in its existing
  backing region. The new initialized prefix and count survive. Committing
  pages inside that region does not advance the stack cursor.
- An item with a region of its own can require a new reservation through
  `corbo_reserve_item_region`. Its lifetime follows the surviving item.
  Even though construction occurred in the block, rewinding across that
  reservation would invalidate the vector. Consider this for **every**
  enclosing boundary on the same stack.
- Use the existing placement plan for escaping results, captures and
  attached storage. Keep surviving reservations outside the reclaimed
  suffix or use ordinary individual release and delayed reclamation.
  A protected reservation on another stack stays on that stack.
- Complete required operations, cleanup and restitution in the planned
  order on each exit before retiring their storage. A scope exit cannot
  shorten an outstanding asynchronous use. Suspension alone never pops
  a scope. A cursor operation never calls destructors or undoes a write.

### Copying into an existing container

**Approved.** Ordinary C++ variables belong to C++. Corbo brackets the
native call. Application C++ code does not invoke `release_scope()`.
Only explicit Corbo allocations use the attached datastack. To keep
contents after a native call, copy them into storage owned by the
destination. Saving a pointer to a temporary or copying only a String
descriptor violates this convention in unchecked code.

For a vector of Strings, prepare the next slot at the vector's own
initialized prefix. Construct the descriptor there and copy the UTF-8
bytes into a region attached to that slot. Publish only after construction.
The vector decides when the item ends. Dropping the last item or destroying
the vector retires its attached region. The caller's slot does not move.
The same storage-provider rules apply in both languages.

A slot can predate the native call while its new byte region lies above
the entry cursor. Close the native boundary without rewinding over that
region. Already retired intervals below it join the dead suffix when
the surviving region ends. This is ordinary delayed reclamation on
the same datastack. No separate region cursor is needed.

### Who knows about native allocations?

**Approved.** The planner knows the boundaries of `unchecked` and
`@c++`, the Corbo inputs, and any declared result or storage that must
survive. It does **not** need the number, types, sizes, allocation order
or control flow of objects created privately by C++ through the attached
Corbo runtime. This supersedes the earlier suggestion that the compiler
lay out a scratch buffer for C++ locals. Native block contents stay opaque.

Ordinary C++ objects use C++ storage. Only operations that request Corbo
storage advance the Corbo workspace cursor. For example, an attached
vector over an existing descriptor requires no new reservation. Creating
a new Corbo vector through the runtime can reserve a descriptor followed
by its region, including alignment and a forbidden tail. Both reservations
advance **one cursor on one datastack**. No separate region stack or
second cursor is involved. The following illustrates one possible order.

```text
before call   [ caller storage ]
                               ^ entry
during call   [ caller storage ][ vector ][ region + tail ][ Corbo locals ]
                               ^ entry                                    ^ cursor
after cleanup [ caller storage ]
                               ^ cursor
```

A mark protects a boundary on the invocation's workspace. The receiver
can live on a different stack. Marking the workspace never gives permission
to rewind the receiver's stack. Nested calls using the same workspace
close their marks in reverse order. Independent executions must not
interleave unrelated allocations in the same scope interval.

A `valueof<T>` expression is visible to the normal Corbo pipeline. It
does not extend the lifetime of an address. Its absence cannot establish
that the suffix is dead either. For example, native code may construct
a new child region for an item in an older container. A native operation
using a temporary-only mark must keep all surviving storage outside that
interval. Use a preplanned destination or the ordinary release path when
that guarantee is unavailable. The unchecked caller is responsible for
respecting that boundary. The compiler cannot infer it by inspecting C++.

### Automatic native scope management

**Existing.** The [native scope stage](../docs/stages/131-native-scopes.md)
resolves the indexed native access into a balanced memory mutation.
The enclosing `unchecked` lexical scope keeps its ordinary planned
entry, exits and cleanup. Only the opaque invocation needs a dynamic
floor. Each visit to `@c++` receives its own guard. A synchronous helper
called from that block shares the same workspace.

```cpp
// Schematic compiler output, including the generated call boundary.
{
    const auto runtime = corbo::Runtime::attach(context);
    corbo::NativeScope native_scope(runtime);
    {
        native_work(runtime);
    }
}
```

The generated guard calls the private `mark()` and `release_scope()`
operations. The application supplies only the inner body. On entry
`corbo_stack_mark` saves the cursor as a floor. A `CorboMark` records
the stack, mark, parent mark and parent floor, distinguishing nested
empty scopes even at identical cursor positions.

Ordinary C++ lifetime rules end the inner locals first. A fresh Corbo
owner performs its typed cleanup and retires its roots through the
ordinary allocator. An attached view performs neither action. Raw
reservations require explicit release. The runtime cannot discover a
forgotten raw allocation or repair an invalid escape. Unchecked code
must respect the planned Corbo exits.

On exit, `corbo_stack_leave` checks the stack and nesting, restores the
parent floor and trims only the dead suffix. A child region attached
to a surviving item keeps its location and charge. The existing strict
`corbo_stack_reset` still rejects any storage above its floor. Both
operations share the same boundary handling. Neither runs user
destructors. A rewind can decommit whole pages as described below. There is no runtime inventory of native objects.

**One scope exit versus one cursor movement.** The generated guard closes
the boundary once. ABI 5 can already move the cursor during individual releases.
A literal single rewind for many reservations would require a change
to the native allocator. One possible implementation would defer cursor
movement for local releases, retire their metadata as usual and coalesce
the dead intervals. At scope exit, rewind once only if the entire interval
from the floor to the cursor is dead. Preserve pinned or surviving storage
and the [cursor-reset invariant](MEMORY_ALLOCATION.md). This optimization
is open. Assigning the saved cursor directly would skip cleanup of
bindings, leases, exported addresses and memory accounting.

### Cleanup of runtime-created objects and physical reclamation

**Approved.** An address stays fixed while its value is live. Ending
the value, freeing its slot and returning backing to the OS are distinct
operations. A cursor alone cannot close a file or finalize an element.

1. Generated Corbo code executes the planned cleanup. A C++ owner created
   through `runtime.create<T>()` runs its destructor in normal C++ scope
   order. For a fresh value built directly in a runtime reservation, pair
   initialization and typed finalization at creation. Its noncopyable local
   owner invokes that finalizer once while the binding and its contents
   remain live. Then the reservation retires. This also covers nested
   scopes and an ordinary early return from a native helper.
2. An existing view owns no cleanup. A new item constructed directly in
   an existing container belongs to that container after publication.
   The container finalizes it on removal or destruction. Never give the
   item a second local finalizer. A raw byte reservation alone has no
   type and can only release storage.
3. Rewind the cursor as soon as the dead suffix and active scope floor
   allow it. Never reuse an interior hole or rewind across a survivor.
   Cleanup and logical reuse never wait for a page threshold.
4. By default decommit complete backed pages above the new cursor
   immediately. A workspace can instead set a positive threshold in
   bytes. When the total eligible backing reaches that threshold, return
   the entire eligible suffix of committed pages to the OS. Exclude
   virtual gaps, live boundary pages and inaccessible guard pages.
   Keep the virtual reservation and all surviving addresses stable.
   Re-evaluate the policy when it changes. Explicit reclamation can
   flush a smaller remainder. Stack shutdown is independent of this
   ongoing work.

The [C++ interface](../docs/stages/131-native-scopes.md#creating-a-local-with-cleanup)
provides `runtime.create(bytes, alignment, tail, init, finalize)` for a
fresh local reservation. Both operations accept a live `CorboBinding`
and must be nonthrowing. `runtime.set_reclaim_threshold(bytes)` configures
the current workspace. This setting does not propagate to other stacks.

Use the same bounded reservations, scope marks and sparse page ranges
for descriptors and regions. There is no ownership validation, object
registry or second allocation plan in C++. Native code remains
responsible for its declared construction and cleanup operations.

## Concurrency, suspension and shutdown

**Problem.** The host may call from several threads, schedule an event
for later or invoke Corbo again during a callback. Sharing a process does
not serialize access to a cursor. An address that was valid at task
creation may become invalid before the first poll.

**Existing rules and proposed entry requirements.**

- The synchronous prototype assumes one driving thread. Supply the actual
  workspace for each invocation. Reentrant calls must preserve the outer
  frame and all active acquisitions. An internal allocator lock cannot
  establish that access to application data is valid.
- A future acquires its inputs at creation. Its result has separate storage
  planned before creation. Suspension keeps live state and obligations.
  Completion carries the async declaration's result contract. Storage
  referenced by that result must survive the frame's destruction.
- A scheduling descriptor identifies an execution. Copying it cannot
  duplicate the future or allow a second consuming wait. Do not equate
  launching an OS thread, driving a future and joining a spawned execution.
  Follow [async execution](ASYNC_RUNTIME.md) and the [provider boundary](../docs/stages/121-async-execution.md).
- Before closing an embedded environment, prevent new callbacks, end or
  drain outstanding work through its supported execution contract and
  retire foreign wake sources. Keep the corresponding runtime, code and
  storage available until all callbacks and cleanup have finished.
  A plugin reload cannot leave native callbacks pointing into unloaded code.
  Shutting down an embedded environment must not terminate the host process.

**Implemented.** Foreign threads acquire private workspaces lazily. Task
callbacks and nested native calls restore their previous workspace on exit.

**Deferred.** Direct async exports are excluded. Future work covers result ownership,
cancellation and module unloading before claiming those capabilities.
Test separate stacks, an outstanding callback during shutdown and a result
surviving completion. Never infer thread safety from an attachment pointer.

## Errors and native failures

**Problem.** A Corbo function can return an ordinary error, a physical
capacity failure can stop execution, and foreign C++ code may throw.
Treating these as one failure mode changes observable behavior.

| Event | Required handling |
| --- | --- |
| Explicit `Result` or other error value | Preserve the active variant, its payload and the applicable result and cleanup contract. |
| Bounds violation, exhausted region or failed `guarantee` | Preserve the specified failure path. Do not return an invented empty value or grow a replacement container. |
| Foreign exception | Contain it in an appropriate exception-enabled native adapter before entering non-throwing generated code. Any conversion to a Corbo error needs an explicit contract. |
| Invalid foreign alias, stale access or incompatible lifetime | Foreign contract violation. Undefined behavior is possible. A runtime diagnostic is not guaranteed. |
| Unsupported export or incompatible target layout | Diagnose the declaration or consumer build before publishing an unusable interface. |

For a vector append, construction precedes publication of the new length.
The prototype uses a non-throwing constructor. It provides no rollback
strategy for an arbitrary throwing C++ constructor. Keep that case open.
The rules for explicit errors remain those of the selected Corbo API.
This proposal does not activate deferred error conversion mechanisms.

## Generation and build integration

**Problem.** A host build can combine a new runtime, an old header and
an object file built for a different specialization. Link success alone
cannot establish that all three interpret the descriptor correctly.

**Existing.** The [runtime CMake target](../stdlib/native/runtime/CMakeLists.txt)
is `corbo_runtime`. For multiple dynamic modules build with `BUILD_SHARED_LIBS=ON`
and link every participant to that one library. The compiler embeds the native sources for standalone
builds. [CMake package support](../docs/stages/123-cmake-dependencies.md)
handles dependencies going into Corbo. Neither facility is a general
application export generator.

**Proposed responsibilities.**

| Producer | Output and reason |
| --- | --- |
| Normal Corbo frontend | Resolve visible declarations, type arguments, access modes and callable relationships once. Unsupported signatures fail at their source. |
| Ownership and memory stages | Validate the Corbo body and save the relevant construction, binding, return, cleanup and layout decisions. The host cannot recover these from the spelling of a type. |
| Executable IR and C++ emission | Produce concrete entries and target facts from the saved plan. Never reparse source to infer the ABI or transplant frontend validation into C++. |
| Native std sources | Keep the C++ std implementations and shared storage helpers available for review alongside std. The compiler generates only the parts that depend on the resolved program. |
| Host build | Compile compatible declarations, generated implementation and runtime for the same target. Reject mismatched ABI facts or stale generated artifacts. |
| Application integration | Translate host events and representations, provide valid live inputs and stop callbacks before unloading. |

The intended consumer package needs matching headers, compiled entries or
generated translation units, runtime linkage and a way to identify the
target, runtime ABI, concrete layouts and selected specializations. Keep
one coherent runtime instance for each attached environment. Linking
independent runtime copies into separate modules can separate static
storage, link registries and service state even within one process.

**Implemented.** `corboc build --lib` builds a static archive and its
matching C++17 headers from the entry module. Use the same target and a
compatible C++ toolchain for the application. The archive includes the runtime
objects. Link one runtime per process. Regenerate the header and relink when
changing the Corbo program or compiler. A stable application ABI across
compiler releases and shared-library distribution remain open.

## Verification and evidence

### What was measured

The layout measurements above use `sizeof`, `alignof` and `offsetof` on
the actual C++17 records with the native header, compiler support and
prototype declarations on 64-bit macOS. A useful repeatable check is:

```cpp
// Measurement fixture for this target and baseline only.
static_assert(sizeof(void*) == 8);
static_assert(sizeof(CorboAddress) == 56);
static_assert(sizeof(CorboBinding) == 64);
static_assert(sizeof(corbo_generated::Ref) == 88);
static_assert(offsetof(corbo_generated::Ref, data) == 72);
static_assert(sizeof(corbo::Mapped<Sample>) == 72);
static_assert(sizeof(corbo::VectorAccess<uint64_t>) == sizeof(CorboBinding));
static_assert(sizeof(Sample) == 12);
```

These assertions describe a baseline for comparison. The private operand's
size is not a permanent public compatibility promise.

### Implementation and prototype evidence

| Evidence | Observed result | Limit |
| --- | --- | --- |
| [Generated host bindings](../docs/stages/134-extern.md) | C++ called Corbo functions and methods, selected either original allocation, read a field, retained an independent key across container release and rejected a stale generation. Repeated calls restored the cursor. | Static C++17 archives. Tests cover forwarding an existing key and consuming a fresh handler while preserving its target address and cleanup. |
| Two standalone instances | Distinct stacks and executors, lazy executor reuse, reserve, release and shutdown | Temporary native fixture |
| Attachment with receiver on another stack | Original executor reused, mapped pointer retained distinct field bounds, mapping alone committed no payload pages, pending count changed from 100 to 90 | Handwritten callback, no generated application export |
| [Vector round trip](#matching-a-user-defined-element) | Corbo created storage, C++ updated and appended, Corbo observed both, drop and reuse preserved addresses, capacity and empty removal failed fatally | Historical prototype for one simple inline type |
| Nested native scopes | Two successive inner scopes each released one 64-byte reservation containing two derived spans. The cursor returned to 16 after each, then 8 after outer release. The caller's value changed from 10 to 13. Reset with live storage failed as expected. | Temporary C++17 fixture on macOS arm64 using the existing ABI 5 runtime. No compiler lowering tested. |
| Earlier strict-reset prototype | A temporary C++17 harness attached to one workspace. Two calls each reached 1,488 bytes across six reservations and returned to 112 bytes across two. Outer exit left zero live reservations at cursor zero. Closing early failed with `reset across live storage`. | macOS arm64, ABI 5. C++ destructors released simulated descriptor and region reservations. No compiler lowering, actual container construction or single-rewind optimization tested. |
| [Generated native scopes](../docs/cycles/NATIVE_SCOPES.md) | Repeated and nested calls, live workspace, lazy executor, delayed release and copied String bytes surviving native exit | The public Vector API supports the String item layout. See the separate callable tests for application methods. |
| Compact access candidates | Field budgets by construction only | No demonstrated throughput, cache or binary-size improvement |

The [native vector tests](../stdlib/native/runtime/tests/runtime.cpp)
and Corbo clients for [integers](../tests/support/native_vector.crb)
and [Strings](../tests/support/native_scope.crb) are permanent regressions.
The [CMake adapter test](../tests/packages/cmake.rs) verifies a user-defined
inline item, including cleanup by both languages. Earlier prototype
measurements describe their original fixtures only.

### Acceptance criteria for implementation

1. **Startup and attachment.** Test each entry mode in its own process.
   Call across a shared library boundary twice and verify a single boot,
   the same runtime identity, restoration of the outer workspace and
   region setting, and one shutdown by the startup owner. Separately,
   exercise two independent environments through the existing SDK. Prove that attaching
   preserves each cursor, executor and committed byte count. Exercise a
   receiver on a different stack. Detaching must leave the creator usable.
2. **Addresses.** Cover alignment gaps, forbidden tails, exact end access,
   zero-size identity, an empty range, nested narrowing, immutable spans,
   delayed release and slot reuse. Check page commitment before mapping
   and after touching a sparse subrange. Do not rely on undefined behavior
   from deliberate stale-pointer dereferences as a test oracle.
3. **Layout.** Build a matching user type and reject changed offsets,
   size, stride and alignment with static assertions. Include a padded
   struct, nested fields, a fixed array, a tuple and each enum arm.
   Check field encodings and object lifetime independently of `sizeof`.
4. **Shared std.** Repeat the append, read, update and removal sequence
   in both directions. Keep a second attached view and observe current
   lengths through it. Test a read-only range and a view without growth
   authority. Verify nested regions and exactly-once cleanup before
   supporting nontrivial items.
5. **Bindings.** Build an independent C++ host against actual generated
   exports. Exercise a scalar key, a receiver, a scoped address, an
   independent key, conditional sources and a stale generation. Verify
   storage identity and cleanup. Reject unsupported signatures at compile time.
6. **Async and failure.** Test supported scheduling, shutdown, exception
   containment and isolated fatal cases. Check that results do not depend
   on a released future frame. Explicitly diagnose unsupported entry forms.
7. **Cost.** Compare a direct generated call, the full mapping and each
   compact candidate with identical inputs, target and compiler flags.
   Separate attachment, first page touch, steady-state reads, append,
   callbacks and cleanup. Consume the output, inspect optimized code and
   report retained bytes, allocations and representative timings. Reject
   any apparent gain that changes required behavior.
8. **Native scopes.** Test two native blocks sharing an outer acquisition,
   nested calls, repeated execution, early Corbo exits and a block requiring
   no allocation. Vary native object counts and region sizes at execution
   time without changing the plan. Check cursor positions, cleanup order,
   rejection of premature reset and survival of an appended item with
   its own region. Cover a receiver whose home differs from the workspace.

A result must state the target and implementation revision, identify
which directions were exercised, and distinguish layout checks, prototype
execution and verified public interoperability. A passing native harness
alone does not establish support through the compiler pipeline.
