# 127 — Constraint inheritance

`inherits` attaches constraints to a new result. The grammar accepts one
formal name or `self` at the return suffix. It cannot be combined with a
return alternative. The input stays usable, so a retaining parameter
cannot serve as that input. A unit result has no descriptor.

```corbo
struct Ticket {
    id: i64;

    new(id: read i64) { self.id = id; }

    new(source: read Ticket) inherits source {
        self.id = source.id;
    }

    fn duplicate(self: read) Ticket inherits self {
        return Ticket::new(self);
    }
}
```

The builder retains the suffix and the input's source span. Symbol resolution
binds the name as a formal. Type resolution saves its zero-based position in
`ReturnContract.inherits`, counting the receiver. This is separate from the
alternatives permitting identity or containment in `from …`.

## State transitions

1. The shared signature operation resolves the evaluated input. It skips
   the temporary call acquisition to read the original descriptor's durable
   restrictions. A temporary `read` introduces no persistent restriction.
2. The normal owner stack still records the first, exclusive member. For
   additional members the frame index holds a `HashSet<AddressId>` per
   predecessor position. Each membership has its own guarded structural
   fact. Overlays, rollback and saved queries use the same facts. There is
   no enumeration of subsets and no separate owner stack for each clone.
3. The descriptor carries the reverse membership with its stable identity.
   Moves keep it, temporary calls restore it, and derived descriptors join
   the original set. Scope limits follow the contents. The underlying
   acquisition retains its exact region and bounds. An inherited mask
   supplies no access capability.
4. Only destruction removes the member. Keep the mask in force throughout
   `clean` and child finalization. An ordinary stack pop can restore
   the predecessor's contents while peers remain. Access and settlement
   still require an empty masking set under the current guard.
5. On successful constructor completion the compiler attaches the symbolic
   input relationship to initialized `self`. The body checker verifies every
   actual return. A wrong formal, an undeclared inherited constraint, an
   unrelated result or returning the input itself fails conformance.

## Physical execution

The planner sees independent construction and ordinary binding transfers.
The executable IR has no operation for sharing a mask. Neither the payload
nor its address is implicitly copied. Cleanup follows each actual descriptor.
The [mutex design](../../specs/STORAGE.md#constraint-inheritance) is one consumer
of this mechanism. See [typed location provenance and guard restitution](130-generic-mutex.md).

## Diagnostics and verification

`E0407` distinguishes a consumed source, a unit result and a body that
fails to return a distinct descriptor carrying the named constraints.
The last diagnostic links to the declaration. An unknown input fails
earlier during name resolution.

Run `cargo test --locked --lib --test diagnostics --test backend inherits`.
The state test independently guards 24 members, repeats insertions and
rolls back a failed release. Source tests cover formal positions, delegation,
read restrictions, scope escape, branching, moves, early destruction and
restitution. Native tests check cleanup order and exercise a generic async
method that suspends before returning the new descriptor.
