# 114 — Storage providers and in-place Vector construction

The [language contract](../../specs/STORAGE.md) separates the choice of a
destination from the initialization of an item. The installed
[Vector](../../stdlib/src/collections.crb) supplies the destination. A
struct supplies its [constructor overloads](126-constructor-overloads.md).
The scalar initializer uses the ordinary value copy. All three are expressed through the normal compilation pipeline.

```corbo
struct Point {
    x: i64;
    y: i64;

    new(x: i64, y: i64) {
        self.x = x;
        self.y = y;
    }
}

#(datastack:region_size=1K)
fn main() i64 {
    let points = Vector<Point>::new();
    let i = 0;
    while i < 3 {
        points.push(i, 40);
        i += 1;
    }
    let p := points.index(2);
    return p.x + p.y;
}
```

With `use std::Vector;` and the std source directory configured, this
program returns 42. A Point occupies 16 bytes. The three constructor
destinations begin at byte offsets 0, 16 and 32. The result of each
insertion is unit. The explicit acquisition of p is temporary.

## Declarations and call typing

1. [Grammar](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/corbo.ebnf) and CST distinguish the provider marker,
   the alias declaration, the system method and a reserved `new` member.
   The AST preserves the provided type, the backing name, alias identifiers
   and the method flag with source locations. `Type::new` keeps its existing
   meaning.
2. The resolver binds the type in the provider's generic environment and
   the backing name in its member scope. Declaration typing requires a field
   of exactly `[T]`, a single private synchronous `system fn offset(self) usize`
   and distinct aliases. An alias cannot shadow a field or method. A system
   method cannot be selected by an explicit call, including through an
   associated path or from unchecked code.
3. [Provider selection](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/types/storage.rs) uses the resolved receiver
   symbol. It substitutes the owner's actual arguments into the marker. A
   generic template waits for a concrete element type. Both instance spellings
   resolve to the same unit-returning callable interface. Neither takes
   explicit type arguments or yields a free-standing callable.
4. Saved member and call tables carry the backing field identity, concrete
   element type, offset invocation and optional element constructor invocation.
   Body typing schedules these specializations like other protocol calls.
   Visibility is checked from the caller's module. Constructor parameters
   retain their types, partial selections and qualifiers. Integers, floats,
   bool and char take one readable operand. An enum needs a separately
   specified variant construction operation.

## Executable flow and ownership

[Call lowering](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/ownership/lowering/protocols.rs) acquires the
provider first and evaluates arguments left to right. Ordinary constructor
argument lowering applies the saved contracts. Scalar initialization acquires
the source for reading, copies its contents and restores that acquisition.
An existing temporary obligation stays on the source.

| Flow operation | Effect |
| --- | --- |
| `BeginInitialization` | Initialize each growing descriptor with length zero and its own creation-time capacity. |
| `RuntimeExtent` | For a self-contained provider item, keep the exact initialized count in the descriptor. This operation changes only the validator's representation. |
| `Invoke` for offset | Execute the provider body once and restore the receiver to the enclosing construction operation. |
| `StorageDestination` | Require writable, non-derived sequence storage. Check the byte offset and prepare a vacant cell. A scalar copy completes and publishes here. |
| `Invoke` for a constructor | Pass the prepared cell to the existing constructor as its result destination. Normal implicit self initialization and CORE-07 apply. |
| `PublishStorage` | Transfer the completed item to the initialized prefix and retire temporary ownership names without running cleanup. |
| `AppendSequence` for individually tracked items | Keep the item's independent obligations or reservations using existing insertion evidence. Use the same prepared cell for publication. |
| `Finish` | Settle argument and receiver acquisitions in the ordinary flow. |

A prefix represents a contiguous run of definitively owned items.
`Count(None)` denotes a runtime extent. The descriptor still contains the
exact length, including zero. The validator retains address bounds, read
restrictions and active partial acquisitions. A loop can revisit the same
state after each insertion because it adds no permanent per-iteration
owner to the proof. Runtime indexing checks the actual length. A returned
field of an indexed struct must match the selected element witness and
every component of the projected path.

When the owner dies, the shared sequence finalizer visits the initialized
prefix in reverse order. A representation that carries separate obligations
keeps the existing individual witnesses. Its retained suffix and remaining
prefix have distinct cleanup responsibilities. No user cleanup runs just
because the constructor's temporary name ended.

## Placement and native execution

The [planner](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/memory/planner.rs) binds a constructor result site to
`StorageBase::Prepared` at the construction expression. Its site has component
placement. A prepared slot is a transient bounded binding. There is no
intermediate item reservation, relocation or per-item address word.
Successive loop visits may have different activation identities. Linked
reservations belonging to the same physical root still follow that root's
reserve and release order on every visit.

The [backend](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/backend/lower.rs) consumes the saved cell layout
and destination. The [emitter](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/backend/cpp.rs) compares the callback's
byte offset to the checked product of length and stride. It uses
`corbo_position_prepare` to derive precisely that next span from the growth
limit. A gap, overlap, misalignment, missing growth authority, overflow
or exhausted region fails before initialization. The ABI stride includes
tail padding and charges one byte for a zero-sized identity.
The provider's arithmetic uses the ordinary checked operator lowering.

The constructor must return the supplied destination. The backend keeps
the full prepared span through construction, even when the element's own
layout has size zero. `commit_backing` checks the prior descriptor, commits
the span and publishes the new count. Failed checks never publish an item.
No special branch in the compiler recognizes the name Vector.

## Limits

- [Stage 115](115-stdlib-completion.md) extends the prefix to items with
  their own independently reserved scalar buffers.
- A scoped receipt, other growing field, callable, future or opaque
  component still uses individual evidence. The loop guard follows the
  storage across receiver restitution. It rejects unbounded growth of
  individual records, including a loop that would reuse a nested backing
  reservation for several live elements. Dynamic selection requiring an
  unavailable individual identity remains a diagnostic.
- The raw sequence `push(value)` retains its existing acquisition contract.
  Mixing an individually tracked suffix with a new summarized prefix is
  rejected. The compiler does not silently forget the suffix.
- The protocol defines append at the initialized boundary. [Object pool
  reuse](116-caller-scope.md) reacquires an existing item. Fallible constructors
  and enum variant selection remain separate decisions.

## Verification

Run the following from the repository root.

```sh
cargo test --lib storage_provider
cargo test --test backend storage_provider
cargo test --test packages storage_provider
cargo test --no-fail-fast
```

[AST tests](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/ast/builder/tests.rs) check reserved names and alias grammar.
[Construction tests](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/ownership/constructor_tests.rs) cover invalid
declarations, scalar availability, constructor contracts and loop safeguards.
[Native tests](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/tests/support/backend_sequences.rs) observe evaluation
order, generic specialization, zero-size identity, padding, reverse cleanup,
scope restitution, bad offsets and exhaustion. [Package tests](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/tests/packages.rs)
exercise cross-module visibility and the installed [byte loop](../../stdlib/tests/vector.crb).
