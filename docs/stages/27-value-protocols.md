# Value protocols and control binding types

`ValueTyper::resolve(&mut Program)` requires saved call typing. It uses a shared
constraint worklist over the indexed AST and saved type data. Shared operations
select members, specialize signatures, check calls and refine builtin operators;
no earlier pass, source parser or AST builder is invoked. This joint worklist
allows a protocol result or pattern binding to unlock another call or member.

`Program::typing().value_types()` (also `Program::value_types()`) owns the results.
`index(node)`, `binding(node)`, `iteration(node)` and `question(node)` expose saved
source IDs and semantic TypeIds. Publication is transactional and clears numeric
validation. Upstream call publication invalidates value typing.

## Indexing

Nominal and feature-constrained receivers use an instance `index(self,
position: usize)` method. It must be synchronous and have no method type binders.
The saved receiver signature is specialized and checked; its result supplies the
indexed value's type. Builtin values do not gain an implicit method namespace.
Position expressions acquire usize context before defaults. No bounds check or
runtime indexing implementation is performed by this pass.

## Bracket range calls

`object[x..y]` uses an AST-built ordinary `range(x, y)` call. The method's two
parameters must be integer types; inference, generic/feature constraints and
result typing use shared call operations. `ValueTable::range_call(node)` links
the source range node to its saved CallTyping. The source endpoints are explicit
and the API supplies half-open interval semantics and bounds checks. No Range or
Bound argument type is constructed. See [range access](59-range-access.md) for
construction, stage boundaries and native execution coverage.

## Iteration and bindings

Range endpoints share one integer type and the binding has that element type.
A value loop evaluates the source once. A visible synchronous zero-argument
`iter(self)` supplies the cursor when present. Otherwise the source itself
is the cursor. A declared invalid factory is an error. Each step calls a
synchronous zero-argument `next(self)` on the cursor. Its result has two
variants. The `#(?)` variant ends the loop. The other supplies Unit, a single
value or an ordered tuple according to its payload count. Existing method
constraints work for either protocol.

```corbo
fn main() i64 {
    let values = [20, 22];
    let total = 0;
    let cursor = values.iter();

    if let first = cursor.next() {
        total += first;
    }
    for remaining in cursor {
        total += remaining;
    }
    return total + 0;
}
```

`for item in values` creates a fresh cursor. `for item in cursor` continues
at its current position. Both `[T; N]` and `[T]` use the ordinary
[std array cursor](../../stdlib/src/array/iter.crb). Its scoped Handle
acquires the source. Its position starts at zero, outside the array layout.
A fixed array visits N elements. A growing sequence visits initialized items
in order. Empty sources immediately return None. Scalar payload construction
uses normal scalar copy behavior. A struct element remains at its original
address and changes to its fields persist. The element must be restored
before a new acquisition through that cursor. Finish an explicit cursor's
scope before accessing the original array again. The cursor inherits the
Handle's send restriction across suspension.

Member resolution saves the specialized factory call. Iteration typing
records the source, cursor, optional factory, step and question result.
Body typing enqueues these specializations even for implicit calls. Ordinary
receiver calls, tag tests, extraction and scope exits drive ownership, memory
planning and executable lowering. Only a temporary cursor finishes at loop
exit. See [verification](../cycles/ARRAY_ITERATION.md).

`if let` and `while let` select the unmarked payload of the returned
question enum. Both `=` and `:=` bind the same type. The operator decides
how the binding acquires the value. See [conditional bindings](36-assignment-operators.md#conditional-bindings).

Match bindings use the scrutinee type; enum payload patterns instantiate saved
variant signatures, check enum identity/arity and recursively type their bindings.
Literal patterns must agree with the scrutinee's scalar category. This pass does
not prove exhaustiveness or reachability.

## Questions and body consistency

Question expressions extract the success payload. Plain propagation checks that
the enclosing result uses the same enum declaration and compatible failure
payload, allowing different success arguments. `?.return` requires Unit;
`?.return(value)` checks that value against the enclosing result. Loop-branch
validity and restitution across those edges belong to control-flow analysis.

Ordinary if/while conditions require bool. Named result omission denotes Unit;
explicit returns and direct body tails must match the declared result. Closures
use their inferred result and form their own boundary. This checks value/type
consistency, not an all-path return proof.

Assignment targets follow saved base symbols and field/index projections. Simple
assignments constrain the right-hand value to the target; compound assignments
use the established builtin operator rules. Shifts allow an independent integer
count. Place/projection source nodes receive types. Mutation permission, read
contracts and availability remain ownership checks.

Tests cover nominal/constrained indexing, exact index signature validation,
iter/next with generic payload specialization and feature constraints, let
bindings, variant arity/type bindings, Unit returns, bool conditions, transactional
errors, reruns and invalidation. The completion ledger records remaining dependent
cases; a successful pass is not by itself final type-stage completeness.

## Ownership-lowering metadata

Let conditions now retain their already selected success/failure variant IDs,
source type and payload type as `ValueTable::question(condition_node)`.
`ValueTable::initialization(condition_node)` records the chosen operator
and payload type. The condition identifies the payload evaluation. Its
call keeps a separate identity for the whole enum. Partial
`with` bindings retain the resolved selection type as
`ValueTable::with_view(binding_node)`. Selection runs in this type pass using the
existing semantic field-selection operation; later ownership analysis only reads
these results. Concrete body contexts retain their own contextual table.

The assignment amendment additionally saves `InitializationTyping` by declaration
NodeId and distinguishes Assign from Temporary in both declaration and assignment
records. Indexed places retain `IndexTyping` for their selected implementation.
See [Assignment operators](36-assignment-operators.md). Destination lifecycle checks
are performed against ownership state, never inferred from field/index syntax.
