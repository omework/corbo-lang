# 34 — Guarded ownership flow

Normal implementation: [evolving_flow.rs](../../compiler/src/ownership/evolving_flow.rs),
[flow_schedule.rs](../../compiler/src/ownership/flow_schedule.rs),
[evolving.rs](../../compiler/src/ownership/evolving.rs), and
[guarded_proof.rs](../../compiler/src/ownership/guarded_proof.rs).
[Stage 80](80-evolving-scope-state.md) records the replacement's integration status.
The subsequent main-first signature/mutation cutover is in progress in
[Stage 90](90-normal-mutation-cutover.md). Its normal driver is switched, but
general contract mappings and the full regression boundary are unfinished.
The former concrete worklist and canonical-world interpreter are compiled only
for finite test oracles. They are not a production fallback.

## Saved input and working state

AST lowering produces a typed `CallableEffects`/`FlowGraph` once. Instructions
retain NodeIds; places retain graph-local SlotIds and typed component/selection
paths. Saved graphs, shapes, symbols and types are the runner's inputs. Execution
does not inspect source syntax or invoke an earlier compiler pass.

One non-cloneable `EvolvingScopeState` holds current binding phases, position
facts, structural fields and conditional region-owner stacks. Availability and
masking are derived from stack membership and its selected top. Ended and consumed
bindings do not become vacant initialization destinations. Owned values and
immutable constant operands remain distinct.

Primitive transactions journal touched fields and identity edits, then discard
rollback data at commit. A lexical/call scope retains its own edits and suspended
parent continuation. Ending it settles initialized locals through the common
finalizer, exports permitted owners and inherited edits, and resumes its parent.
It does not restore an instruction checkpoint. Call scopes isolate SlotId
namespaces. A suspension preserves the actual live state and validates cancellation
with the shared finalizer; it is not a normal scope exit.

[CORE-07](92-definitive-fields.md) checks field contents with the same guarded
owner stacks used for finalization. A temporary whole-struct argument can have
a predecessor while each of its fields remains definitively owned.

## Comparison facts

[The fact collection](../../compiler/src/ownership/evolving/facts.rs)
maps each fact to the guard under which it is true. A single unconditional
set would lose the distinction between the two successors of a branch.

1. For direct integer names and field paths, `Compute` preserves the two
   evaluated operands and the Boolean result. The true edge of `!=`, `<`
   or `>` establishes distinctness. The false edge of `==`, `<=` or `>=`
   does the same. The Boolean guard can survive a copy or an early return.
2. `Evaluated(selection, address)` records that the saved subscript still
   equals the current integer in that storage. `Distinct(a, b)` uses a
   canonical pair of current values or frozen selections. Selection can
   precede comparison or follow it. Both operations update current facts
   immediately without traversing previous instructions.
3. The sibling check first intersects reachability, presence and masking.
   For two saved element projections it looks up the pair and checks that
   the conflicting paths imply the distinctness guard. Failure leaves the
   existing region comparison and diagnostics in force. A fresh selection
   ID establishes no inequality by itself.
4. Writes, including writes through a temporary owner, remove affected
   evidence only on the writing paths. Opaque effects forget current
   relationships. Frozen comparisons survive until the affected projections
   are released. Primitive rollback restores fact edits with the existing
   transaction journal.
5. The scheduler marks loop headers using its existing graph order. An
   incoming relationship on mutable storage is conservatively forgotten
   at the header. Each traversal can establish it again in the condition
   or body. The compiler does not assume a comparison made before a loop
   is a loop invariant.

The collection records direct comparisons. There is no general solver
for arithmetic expressions, transitive inequalities or arbitrary Boolean
formulas. For example, `i != j` cannot prove `i % 2 != j % 2`. These facts
are internal to ownership validation. Native code evaluates the ordinary
source comparison and checks bounds. It maintains no table of live indices.

## Guarantee

The reserved word `guarantee` starts a statement. Its CST production is

```ebnf
guarantee_instruction
    = GUARANTEE, LEFT_PARENT, boolean_operation, RIGHT_PARENT, SEMICOLON;
```

`GuaranteeInstruction` keeps the expression identity and the statement span.
Typing requires a Boolean in each concrete body. The statement creates no
binding of its own. Its expression contributes ordinary reads, writes,
calls and temporary lifetimes.

The flow builder lowers each evaluated operand through the same
`TestBoolean` and temporary finalization as an ordinary conditional. For
`!` it swaps targets. For `&&` and `||` the right operand is reached only
when needed. Every successful path leads to one continuation. Failure ends
at `GuaranteeFailed`. The latter records the matching continuation for
analysis only and has no executable successor.

For two integer places, the possible orders are less, equal and greater.
The state stores guarded exclusions as `NotLess(a,b)`, `Distinct(a,b)` and
`NotLess(b,a)` respectively. A new comparison can exclude an order or force
the only one left. The usual write invalidation applies. On the success
edge of `guarantee(i != j);`, the existing projection check can therefore
use distinctness immediately, without a runtime alias check.

The flow agenda reuses its graph traversal bitmap in bodies containing
guarantees. Only blocks entered under a nonempty guard count. At convergence,
a reachable failure with no reachable success produces E0418 at the condition.
Checking each operand separately would incorrectly reject `a || false`.
An unreachable statement alone supplies no evidence of a contradiction.

After planning, constant evaluation checks the typed expression with the
existing constant dependencies, arithmetic and target layout values. A
constant false result produces E0705. A nonconstant operand leaves the
runtime test in place. There is no evaluation of user calls at compile time.
The compiler does not attempt general theorem proving or constant propagation
through arbitrary mutable locals.

Planning uses the same flow and temporary bindings. Backend IR carries the
failure span to the ordinary fatal runtime operation. The native diagnostic
reports the statement line and column. Release builds preserve effects and
failure semantics. No runtime ownership facts are emitted.

See the [verification record](../cycles/GUARANTEE.md).

## Scheduling and calls

`FlowAgenda` contains only activation, cursor/continuation and GuardId. SCC/RPO
ordering coalesces predecessor guards before common acyclic suffixes. Neither a
frontier item nor a join contains a copied ownership environment or a complete
execution case. Boolean copies retain value correlation; writes and unknown
native effects update/invalidate the corresponding value facts independently
of storage identity.

Instructions request calls, clean callbacks and suspension checks through the
same dispatcher. Arguments are evaluated/acquired before an isolated call scope
is entered. The normal mutation scheduler now applies saved declared interfaces
and collects callees for later main-first levels. It does not enter the callee
graph or use the preceding solver as a fallback. Missing general result and
poststate mappings stop the draft explicitly; Stage 90 tracks those regressions.
The dependency-first equation producer is now test-only. Ordered entry, return,
cleanup and completion witnesses
retain original source coordinates and lexical invocation paths. Recursive applications retain a parametric field/prefix fixed-point certificate
and their finite primitive witness dependencies; missing or unclosed contracts
still stop publication. See Stage 80 and OWN-041. No depth cutoff or harmless
effect assumption substitutes for a discharged contract.

A value-less return has no callee payload. Source-call adaptation can produce its
Unit expression binding in the resumed caller. Implicit cleanup does not request
such an expression result. Explicit Unit values retain ordinary value semantics.

### Runtime-selected inputs

A call such as `slots[i].reset()` has one receiver. The saved alternatives
link that receiver to each candidate slot under its own index condition.
In the local equation arena, import these selection conditions before
the Boolean and tag facts of the items. An ordered decision diagram can
then choose the item before considering its contents. Importing all tags
first can force a split on every unrelated item.

`Equations::project_call` joins the callee requirement with every saved
formal-to-actual implication. Each term goes into the bucket for its
first remaining invocation-local predicate. Process buckets in predicate
order. Quantify a predicate only after joining all terms that depend on
it, then insert the resulting term under its next predicate. Terms with
no local variables still constrain the caller. This uses the identity
`exists x (A and B) = (exists x A) and B` when `B` does not mention `x`.
Caller guards, original witnesses, reachable paths and analysis budgets
stay intact.

The equation tests compare the result with full conjunction followed
by projection for shared, conditional inputs. A second test bounds node
growth for 32 independent bindings. The native `indexed_receivers` tests
exercise an indexed call over 16 slots with four possible tags each.

## Cycles

A repeated cursor alone is not convergence. At real cyclic entries, the runner
compares independently versioned resource fields at saved entry/reentry points.
Exact equations preserve identities directly. Relational equations consistently
bind prior predicate variables and compare complete factored field relationships,
including bounds, initialization, read, owners, predecessors, scope memberships
and execution leases. Projection eliminates equation variables, never ownership
worlds. A proof role cannot conflate coexisting storage or owners and is not a
physical address alias.

Each closed frontier saves its equation and incoming CFG-edge points and emits
an indexed CycleClosed witness. Memory reuse consumes these certificates and
checks live storage, pins, bounds and restitution dependencies. Removing a
certificate cannot leave a valid sampled-edge reuse proof. Persistent unbounded
sequence insertion keeps its explicit finite-contents-summary diagnostic.

The existing 4096 work budget remains. Exhaustion rejects the draft; no returning
path, acquisition, construction or cancellation proof may be dropped to fit it.

## Saved outputs and consumers

`GuardedBodyProof` contains ordered operation/action witnesses and independently
versioned resource columns. A step keeps source coordinates, before/ending point
IDs, edges and resolved operands. It does not retain bindings, owner-stack roots,
structural trees or before/after ownership maps. Publication records changed
resource fields; later queries retain conjunctions of their original guards.

Publication registers each changed position once in a batch. For the region
query it visits only outermost changed paths, grouped by scope, owner and
address. The inclusive descendant index covers new and historical links.
Every field update keeps its own guard and storage evidence. Fixed arrays
use [one resource with partial selections](125-fixed-arrays.md#one-array-resource).

Saved construction paths distinguish sibling births within one primitive.
Invocation resources retain actual input/output identities and all construction
witnesses. Metadata recipes must agree across every static-point visit; conditional
recipes need a covering runtime witness. Cleanup recipes retain ordered variant
guards and the actual invocation coordinate. Native access requirements are checked
at the executed boundary, preserving inherited read restrictions without treating
a whole call as unconditionally writing.

Memory planning, coverage and backend lowering read these successful resources.
They do not reconstruct an ownership environment or replay validation. The
analyzer publishes the converged successful proof itself after discharging its
finalizer hypotheses; it does not rerun ownership merely to rebuild publication.

## Verification

`tests/evolving.rs` exercises the normal Program pipeline, including independent
conditional calls, real cycle equations, invalid second-iteration consumption,
changed-flag correlations, scoped dynamic selections, pending indexed assignments,
native read contracts and distinct nested partial descriptors. Direct primitive
and finite-oracle tests remain complementary. Native tests verify cleanup,
restitution, stable addresses, component access, calls, selection and suspension.
Full-suite status and the unchanged-fixture measurement belong to Stage 80.

EntryResources::initial_booleans captures existing input value predicates once
at body entry for proof composition across call boundaries. It does not retain
instruction state roots or create a second predicate domain in the kernel.
Return annotations no longer carry conditional `when` clauses; this shared
entry resource remains needed by call proof bindings. Stage 83 records the
unfinished public-contract caller-enforcement boundary.

## Enum conditions and temporary payloads

The [language rules](../../specs/RULES.md#inspecting-and-decomposing-an-enum)
distinguish a Boolean test, a positive decomposition and an existing
`if let` or `while let` initializer.

1. The grammar puts `is` and `is not` at comparison precedence. A
   `VariantTestExpression` carries the evaluated expression, variant path
   and polarity. A `DecompositionCondition` carries the expression, a
   payload pattern and an optional guard. Postfix syntax builds an ordinary
   `IfInstruction` containing the original action in a one-statement block.
   Its condition dominates every effect of that action. The grammar excludes
   a bare `if` at the head of a reference expression so `return if (x);`
   has one CST.
2. Package discovery includes short standard variant paths. Resolution
   records the expected declaration identity. Typing checks the owner,
   substitutes concrete payload types and requires the guard to be Boolean.
   The short-name exception depends on the standard declaration identity.
   User enums spelling a variant `Some` must still qualify it. The source
   resolves before introducing bindings. Only the guard and success body
   see those bindings.
3. `variant_branch` uses the ordinary `TestAlternative` terminator.
   Negation exchanges the two edges. When a value is needed,
   `variant_boolean` joins two constant Boolean initializers for one slot.
   The evolving state retains the reachable alternatives on each edge.
   Exclusions accumulate until a write invalidates them. A Boolean test
   of a temporary finalizes that temporary on both edges.
4. `decomposition` opens a condition scope and evaluates its source once.
   `test_pattern` checks the entire nested pattern before `bind_pattern`
   emits a temporary acquisition for each named payload. This includes
   scalar payloads. Wildcards introduce no owner. The guard sees an
   additional read acquisition of each selected position. On success
   these read acquisitions end in reverse order before the body runs.
   The source's own read restrictions remain in force.
5. Mismatch and guard failure leave the condition scope before the
   alternative. A loop back edge re-enters the header with new bindings.
   Ordinary scope exits handle return, break, continue, and cleanup.
   Suspension preserves the selected owners and the current read phase.

See [native lowering](57-enum-backend.md#enum-conditions) and the
[verification report](../cycles/ENUM_CONDITIONS.md).
