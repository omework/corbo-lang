# Stage 116 — Caller-scoped results and reusable pool items

The [scope rules](../../specs/HANDLE.md) govern escape. The
[return contract](../../specs/RETURN_CONTRACTS.md) governs which inputs the result
can acquire. The two compose on an ordinary method.

```corbo
pub fn get(self, i: read usize) scope A<T>
    leaves self - .slots[i] {
    return A<T>::new(self.slots[i]);
}
```

## Source to execution

1. The grammar uses one `SCOPE` word on nominal declarations, before a
   written result type and inside the existing uniqueness annotation.
   `struct X: scope` and `enum E: read scope !send` use the type qualifier.
   The former spelling `scoped` is rejected. A constructor retains its
   implicit result.
2. The CST builder retains the result marker as an AST component with
   source span, parent, node and scope identity. Resolution also visits
   markers on feature headers. The type pass stores `caller_scoped` in
   `ReturnContract`. Callable values, generic substitutions, feature
   comparisons and typed calls carry the same property.
3. Ownership lowering uses `direct_result` to identify the expression
   going directly to an explicitly scoped destination. A returned call,
   constructor, variant, `.await` or task-handle `.join()` can forward that destination.
   `limit_received_result` emits the ordinary `Limit` mutation where the
   result is first received for use. A named local already has a limit.
   The same rule applies to the [direct retained inputs](119-string-split.md)
   of a returned constructor. It never removes an existing constraint.
4. For a single declared source and one typed address field, the saved
   target type identifies the acquisition inside a newly produced holder.
   The binding records the full path through inline struct fields.
   A direct item result still uses its own type. At a keyed call the
   signature selects the element using the frozen key. The resulting
   receipt is installed in the definitive address field through the same
   resource membership operation used by constructors. Successful
   publication checks guarded address targets against surviving inputs
   and the declared paths. Two simultaneous acquisitions require
   provably disjoint keys. Traversal of a partially masked parent follows
   the active children, leaving masked descendants with their current owner.
5. The ordinary flow supplies the result reservation and original bounded
   target to memory planning. Constant evaluation has no new operation.
   Executable IR and C++ reuse construction, address binding, dereference,
   and scope cleanup. No runtime scope table, pool-specific opcode, slot
   registry or additional indirection is required.

## Direct field initialization

The constructor's `self` is the result being built. In
`self.state = MutexState<Dispatcher>::new(self.dispatcher);` the new
state receives the table's destination. A named intermediate keeps
the constructor activation. Neither case extends the target's lifetime.

1. Ownership lowering records the directly forwarded expression and its
   resolved output slot. The [field interface](../../compiler/src/ownership/analysis/field_bindings.rs)
   links that slot to a produced field assignment. It composes child paths
   from the inside out. A real receiving call installs the saved scope limit.
   Forwarding into another direct construction defers that limit again.
2. A formal input stays on the constructor's declared source contract.
   A sibling target is recorded as a pair of relative component paths
   in the concrete shape. The same paths apply to fresh results and
   formal receivers. Each instance uses its own positions. Body validation
   checks the returned membership against the sibling's actual storage on
   every reachable exit. Conflicting targets for one binding cannot establish
   a single internal relationship and fail validation.
3. The ordinary transfer and resource membership primitives acquire the
   sibling. The field's definitive stack entry remains under the active
   member. For a whole-object query the selected subtree must contain both
   the member and its exact predecessor on the same guard. Selecting the
   masked field alone still fails. An outstanding external acquisition
   prevents movement of the aggregate. CORE-07 still checks each field.
4. Logical movement relabels the predecessor and carries live descendants
   through the active member once. Scope settlement and input restitution
   use the same containment query. The saved field order releases the
   descriptor before its target and otherwise follows reverse declaration
   order. Executable finalization consumes this order directly. No runtime
   owner table, extra address slot or mutex-specific lowering is involved.

`cargo test --lib an_internal_receipt` checks the stack transition.
`cargo test --test packages scoped_field` checks direct and named construction,
external restitution, escape, native blocking and async access, whole moves,
nested holders, reversed declarations and rejected direct access.

## Receiving a scoped result

```corbo
fn make() scope Ticket {
    return Ticket::new();
}

fn relay() scope Ticket {
    return make();
}
```

Even if Ticket is an ordinary type, `let t = relay();` fixes the limit in
the block declaring t. Changing relay to `let t = make(); return t;`
fails with E0403. An unmarked return does not forward the destination.
The type qualifier applies to every instance, including direct constructions
outside a factory. Neither marker extends an existing local's lifetime.

A scoped method result also depends on the receiver. The
[guarded requirements](../../compiler/src/ownership/analysis/mutations/requirements/guarded/scoped.rs)
use the saved input and result storage identities of each invocation.
They follow the receiver through a wrapper only where the result reaches
an exit. The ordinary call equations substitute argument and branch facts.
A move preserves the value's identity. Replacement ends that identity.
Every reachable receiver end must have a matching earlier result end.
A receiver can still be used while the result lives, subject to independent
acquisition clauses.

The existing proof recorder indexes the original destruction events. The
scope check reads these indices, the resolved call inputs and the same
guarded result regions used by the call linker. It runs inside the existing
requirement worklist when a scoped method is called. Two facts can cross
a call boundary.

- A returned value depends on a receiver supplied through a particular
  input path. An unrelated local guard that ends inside a helper does
  not impose that dependency on the helper's result.
- Replacing a definitively owned field may end the caller's original
  receiver. Rebinding a temporary parameter instead restores the original.
  A possible replacement can prevent a use. Only actual destruction proves
  the result ended. Cancellation cleanup cannot justify a normal exit.

When both facts reach the caller, the checker compares the exact storage
identities and execution guards. A conditional replacement must be safe
on every reachable branch. No source-level reference, additional method
annotation or backend lifetime check is involved.

The [async mutex](../../stdlib/src/sync/asyn/mutex.crb) exercises both rules.
The [async acquisition](130-generic-mutex.md) constructs its private guard
after obtaining an exclusive grant. The client receives the guard through
`.await`. The finalizer releases
the lock when the guard ends. A local mutex cannot supply an escaping
guard, even on a direct return. No guard is stored in the future frame
for later relocation. All limits are checked before memory planning.

## Pool lifetime

[Pool](../../stdlib/src/collections/pool.crb) is a library policy over
`storage<T>`. Insert constructs at the next unused position. Get returns
a definitively owned, non-send A with temporary exclusive access to one
initialized T. The constructor is module-private. Moving A preserves its
limit and receipt. After A ends, the same index gives access to the same
object, including mutations and any child region. There is no intervening
T cleanup, reconstruction or change in length. At capacity, `next_slot()`
continues to return Full until clear.

A conflicting get or clear while the acquisition lives fails validation.
A runtime index outside the initialized prefix follows the ordinary bounds
failure path. Clear uses `drop_last()` and pool destruction finalizes any
remaining items in reverse order. A different container may define its
own policy through the same storage and acquisition contracts.

## Verification

- `cargo test --lib scoped_receiver` checks conditional replacement across
  helpers, ordinary mutation, and ending a moved result.
- `python3 stdlib/tests/run.py --compiler target/release/corboc async_sync sync`
  builds and executes both mutex clients. The negative cases reject returning
  a previously bound guard and a direct guard from a local receiver.
- `cargo test --lib caller_scope` checks syntax provenance, resolution,
  specialization and feature compatibility.
- `cargo test --test packages -- scoped_handles` checks native calls,
  escape prevention, disjointness, conflict, private construction,
  mutation and restitution. The async test holds a guard across `yield`,
  writes through it and reacquires the lock after block cleanup.
- `python3 stdlib/tests/targets.py target/release/corboc` checks C++ emission
  for both mutex clients on Linux and Windows, x86_64 and aarch64.
- `python3 stdlib/tests/run.py --compiler target/debug/corboc pool pool_full pool_nested`
  compares the native address before and after reacquisition and exercises
  independent slots, full capacity, a nested String region and
  empty values. The pool cleanup trace is `31 10 42 77`. The first three
  items end at clear, then a later insertion ends with the pool.
