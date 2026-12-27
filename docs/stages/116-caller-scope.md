# Stage 116 — Caller-scoped results and reusable pool items

The [scope rules](../../HANDLE.md) govern escape. The
[return contract](../../RETURN_CONTRACTS.md) governs which inputs the result
can acquire. The two compose on an ordinary method.

```corbo
pub fn get(self, i: read usize) scope A<T>
#(return: partial self.slots in scope(i: unique)) {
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
3. For a direct result constructor or variant the caller's activation
   supplies the creation limit. Ownership lowering emits the ordinary
   `Limit` mutation at the receiving call, or at await for an async
   result. [Stage 119](119-string-split.md) extends the creation limit
   through direct, freshly constructed retained arguments. A local created
   earlier or a result from another scoped call keeps its existing limit. Returning either
   must satisfy every existing limit. A result marker cannot rescue a
   local target.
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

- `cargo test --lib caller_scope` checks syntax provenance, resolution,
  specialization and feature compatibility.
- `cargo test --test packages -- scoped_handles` checks native calls,
  escape prevention, disjointness, conflict, private construction,
  mutation and restitution.
- `python3 stdlib/tests/run.py --compiler target/debug/corboc-rs pool pool_full pool_nested`
  compares the native address before and after reacquisition and exercises
  independent slots, full capacity, a nested String region and
  empty values. The pool cleanup trace is `31 10 42 77`. The first three
  items end at clear, then a later insertion ends with the pool.
