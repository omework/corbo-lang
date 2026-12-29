# Enum construction, selection and propagation

This extends [Stage 56](56-composite-backend.md). It consumes current successful
type, ownership, memory and constant resources. `Backend::lower` publishes an
immutable executable snapshot; C++ emission needs neither the AST nor another
invocation of a preceding compiler pass.

## Equality and repeated replacement

For `==` and `!=` the [operator pass](23-operator-types.md) proves that
the tag describes the complete enum value. The backend reads the saved
discriminant layout for both snapshots and operator inputs. It compares
the two unsigned 32-bit ordinals with the usual binary IR. Other uses of
the enum keep its aggregate representation.

A direct variant name such as `State::Busy` creates a fresh value. When
replacing an initialized mutable place of an ordinary payload-free enum,
typed lowering saves the selected variant in `PreparedRhsMutation`.
The shared assignment transition checks the source, destination, access
rights and aliasing. It preserves the destination's owner stack, forgets
the old tag predicate under the write guard and records the new alternative.
The same discriminant transition reopens the alternatives after a call
that may have changed a value.

Memory planning emits `SetInitialized` on the current binding. The ordinary
write instruction installs the fresh tag there. The expression temporary
can end in the current iteration, even if the destination belongs to the
caller or was selected by a runtime index. No reservation escapes the
loop and no second owner is created. Initial bindings, constructor field
initialization, named transfers, scoped or intrinsically read-only enums,
and payload replacements retain their existing placement and cleanup rules.

## Layout and construction

`TypeLayout::enumeration` saves an `EnumLayout`: the discriminant's byte offset,
size/alignment and a variant-symbol-to-u32 map. The compiler ABI uses four bytes
at offset zero and declaration-order ordinals, including payload-free variants.
Ordinals are independent of global SymbolId numbers and native C++ enum layout.
Generic specializations keep their nominal variant identities with concrete
payload layouts. Existing SIZE/ALIGN queries still describe the compiler ABI.

`Instruction::Compose` carries an optional saved `Discriminant` and the selected
payload cells. Payloads are constructed using their planned destinations, then
the descriptor's tag and active selector words are written. Overlaid variants
do not initialize, read or finalize each other's cells. A payload-free name
constructs the same tagged representation without fabricated payload storage.

Only creation constraints in the original source graph supply tag writes.
`RestrictAlternatives` in proof witnesses is a semantic narrowing fact, never a
runtime assignment to an existing discriminant. Transfers transport bounded
handles; they do not copy native C++ structs or relocate live payloads.

## Executable control flow

The IR preserves `Terminator::Variant` with a bounded source place, saved tag and
two successors. It emits a checked four-byte tag load and a conditional jump.
Payload paths reuse the ordinary component-cell operations. A nested pattern
tests its enclosing variant before accessing the next enum or scalar payload.

The source ownership graph already expresses `match`, `if let`, `while let` and
question propagation through `TestAlternative`, component selection and ordinary
scope edges. For [conditional bindings](36-assignment-operators.md#conditional-bindings),
`=` uses the saved unpack and initialization. `:=` can acquire the payload
directly at its existing address. Both use the same tag branch and scope
cleanup. Ordered arms, wildcard/binding arms, nested variants, boolean
patterns and scalar equality retain their original order and successors. This
does not add a match-exhaustiveness rule: unmatched paths follow the existing
validated graph.

`ownership::Terminator::TestEqual` now retains the source place and immutable
expected operand NodeId, with a sign flag for negative patterns. Ownership still
explores both scalar-equality successors and uses the ordinary access primitive.
Backend lowering reads saved NumericLiteralValue payloads or existing character
values; it never reparses numeric spelling. Integer widths, signed minima and
floating-point comparison use the same checked scalar helpers as expressions.

`?` extracts the non-annotated variant. Its annotated variant takes the saved
failure edge: ordinary propagation, return, lazy return-value evaluation, break
or continue. No exceptions or type-name recognition are involved. Multi-value
success payloads form an ordinary tuple; zero-value success supplies Unit. Await
and source-level async emission remain outside this synchronous backend.

Two grammar ambiguities are removed at their source. After a question suffix,
`.return`, `.break` and `.continue` retain their control meaning instead of being
parsed again as ordinary member calls. Ordinary member syntax without a question
suffix keeps its existing grammar. Boolean literals in patterns select literal
patterns rather than also creating bindings named `true` or `false`.

## Finalization and call ABI

The shared boundary explorer uses its existing outcome-choice tape to select an
unknown sum alternative before finalizing its payload. Selection composes the
existing `RestrictAlternatives` primitive; every possible alternative is checked
transactionally. A temporary whole-value possession restores immediately and
does not select or destroy its payload. Equivalent terminal states can converge
after their different guarded finalization effects have been recorded.

Saved Clean actions retain their ordered outer-to-inner variant guards. Native
cleanup short-circuits those tag tests before deriving a nested payload address.
Guarded callback lists are merged using their saved order constraints; conflicting
orders or unexpressed path-dependent ownership differences reject publication.
The source position is resolved by exact owner, scope and address, so an older
suspended owner cannot hide the active parameter owner at the same address.
Cleanup observations survive contract-replay exits as well as instruction exits;
allocations in nested callbacks retain their original body and invocation path.

An incoming wrapper can contain either definitive or temporary possessions.
[Stage 128](128-backend-boundary.md) specializes the cleanup target from
the saved pre-call inputs. A helper can therefore receive both kinds of
payload at different calls, with the same source signature. The active
tag guards each stored payload access. A returned variant that can hold
either an input or a fresh value selects its compiled continuation from
the actual bounded binding. Restituted payloads escape cleanup at this
site. Owned payloads are cleaned once. No hidden ownership arguments
are passed.

## Storage and proof normalization

A returned call outcome may be represented by a witness different from the first
outcome observed at that invocation. Result-destination publication now follows
the saved alias relation to its representative, keeping the whole shared result
reservation outside the callee's reclaimed scopes.

Unpacking a multi-value payload can transport its children into a later tuple.
When a child has several descriptor holders, placement may keep it in its original
caller-provided result buffer if the saved invocation path proves that buffer
exists before construction. Later holders link to that stable storage. Existing
type/layout, scope, overlap and co-liveness checks still apply; a later holder from
another branch is not guessed to be an available early destination.

Unit has no bytes or user cleanup and lowers to the existing zero-bit operand.
Its symbolic ownership operations still run, but native Unit reservations and
stores are omitted. This also avoids treating implicit callback Unit results as
physical allocations at their caller's boundary. Empty user structs remain
ordinary aggregates with stable bounded reservations.

Complete ownership proofs identify unreachable source blocks, including impossible
variant arms. Those blocks and their callees need no fictitious allocation plans.
Reachable non-returning calls remain executable; subsequent unvisited instructions
do not acquire invented storage. Physical plans with genuinely incompatible
runtime placement or reserve/release schedules still fail explicitly.

## Verification and remaining boundary

Native optimized tests cover unit/single/multiple payloads, generic enums, nested
and ordered patterns, signed minima, large unsigned literals, characters, floats
and booleans. They exercise both outcomes of let/question conditions, loop
re-evaluation, break/continue/return, lazy return expressions, failure payload
preservation, returned acquisitions, mutation/restitution through payloads,
replacement and nested/retained cleanup. Owned and temporary payloads cross the
same retained-wrapper helper to verify exactly-once cleaning versus restitution.
An ordinary source-file parser test compiles `?.return(value)` end to end.

Unit tests check the shared finalizer's alternative-specific effects and seed
isolation, unchanged predecessor resources, saved tag/equality IR, immutable
emission, generation invalidation and unreachable/non-returning code. Existing
scalar/composite execution, optimizer load/store checks and native bounds tests
remain regressions.

Strings/sequence backing, partial descriptors, indirect callables and async state
machines remain further backend work. Concrete stored types without finite
compile-time layouts are rejected before this stage; recursive fields are never
silently replaced by links. Recursive destruction through explicitly sized storage
forms still requires an executable recursive finalizer contract when its callbacks
cannot be expanded into the existing finite graph.
The cumulative Error representation is separate from ordinary enum propagation.
Other existing frontend ambiguities and unproved physical escapes are not silently
accepted. The constant ownership policy remains **provisional, to be challenged**.

## Enum conditions

[Guarded ownership flow](34-ownership-flow.md#enum-conditions-and-temporary-payloads)
provides the evaluated place and the resolved variant identity. The memory
planner applies existing scope, acquisition, binding and release mutations.
The guard and body refer to the same payload storage. A failed match needs
no payload binding. A failed guard unwinds its bindings before the next
path reads the original enum.

The executable backend uses the existing discriminant layout and branch
terminator. Nested tests are reachable only through the matching parent
edge. A test used as a value writes a Boolean on each predecessor.
Postfix statements use ordinary control flow, including the original
cleanup and suspension edges. No ownership checks are generated in C++.

A call can make the active payload uncertain. A builtin or unit field
with no cleanup does not need a cleanup disposition to select between
incoming and newly produced storage. The evidence filter applies to both
entry and instruction metadata. It leaves tag checks, ownership validation,
bounded addressing and observable finalization intact.

See the [verification report](../cycles/ENUM_CONDITIONS.md) and the
[separate parameter replacement issue](../ISSUES.md#whole-parameter-replacement-of-a-payload-bearing-enum).
