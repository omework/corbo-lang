# Stage 117 — Primitive methods in std

## Declarations and visibility

The [grammar](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/corbo.ebnf) accepts a package-level `extend` block.
Its targets are integer and floating types, `bool`, `char` and `str`.
They share the method text and each gets a concrete `Self`.

```corbo
extend u16 | u32 {
    fn hidden(self: read) bool { return self == 0; }

    pub fn zero() Self { return 0; }

    pub fn check(self: read) bool { return self.hidden(); }

    #(type:T)
    pub fn ignore(self: read, value: read T) bool { return self.check(); }
}
```

Only the configured std package may declare extensions. The package loader
queues the `std::primitives` tree alongside the requested sources. Its public
methods are available without a `use` statement. Files use the ordinary
module loader, target conditions and source map. An explicit import of an
already loaded module does not register it twice. Other std modules still
follow ordinary module loading. Without a configured prelude, there are no
implicit method implementations.

Blocks can contribute different methods to one primitive. A second declaration
of the same name fails even across files. The declaring module controls
private access. Method bodies keep lexical access to that module. Fields,
constructors, storage callbacks, `clean` and replacement layout properties
are excluded. Extension methods do not add fields or change size, alignment,
assignment, operators or scalar eligibility.

## From syntax to an executable call

1. The [builder](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/ast/builder/declarations.rs) parses each method
   once. A `PrimitiveExtension` holds one `ExtensionTarget` per written type.
   Each target gets ordinary method components before indexing. A shared
   source span therefore has distinct node IDs, scopes and body identities.
   An invalid operation on any target fails checking.
2. [Declaration registration](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/resolver/declarations.rs) checks
   package membership and builds one symbol and member scope per primitive
   kind. This namespace is separate from local variables. The ordinary
   method resolver binds `self`, parameters, generic annotations and bodies.
   `Self` and the receiver resolve to the existing builtin TypeId.
3. [Instance selection](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/types/member_ops.rs), [static paths](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/resolver/paths.rs)
   and [dependent paths](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/types/static_ops.rs) use the saved namespace.
   [Feature checking](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/types/feature_ops.rs) uses that same scope
   to compare concrete signatures, including receiver and parameter contracts,
   and save method witnesses. No name-based exemption exists for map keys.
4. A declaration itself produces no ownership or memory mutation. Its method
   body and calls use ordinary typed flow, acquisitions, validation, placement,
   constant evaluation and executable lowering. Reachable methods pass through
   the same C++ emitter and native toolchain as nominal methods. All key
   algorithms, including explicit native blocks, live in std sources.

## HashMap

[HashMap](../../stdlib/src/collections/map.crb) specifies the key interface directly.

```corbo
#(type:K with {
    fn eq(self: read, other: read Self) bool;
    fn hash(self: read) usize;
})
```

`insert` retains both arguments. A new entry owns its key. A duplicate
keeps the original key, replaces only the value and finalizes the incoming
key. `get` reads a lookup key and returns an independent copy of the value.
The existing allowed list for values remains in force. Each chain step
acquires one entry with `:=`, reads its key and follows its previous link.
Hash equality alone never decides key equality.

User keys must provide an equivalence relation and equal keys must have
equal hashes. The compiler checks the signatures. The implementer is
responsible for those mathematical properties. [Scalar methods](../../stdlib/src/primitives/scalars.crb)
use ordinary equality except that all NaNs form one key. Floating hashes
normalize both zeros and all NaNs. This choice is local to the methods.
[Text methods](../../stdlib/src/primitives/str.crb) compare the immutable
descriptor's byte sequence by length and contents and hash those same bytes.
The provisional constant policy and the non-scalar status of `str` still apply.

## Storage across calls

A prepared entry can own an object constructed before the call. Its existing
address must stay valid even when `insert` returns unit. The ownership lowerer
uses the specialized constructor source contract and shape to select tracked
insertion for externally supplied non-scalar contents. Independent entries
and scalar copies retain the compact initialized-prefix representation.

The [planner](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/memory/planner/sequences.rs) follows the inserted
value's component bindings to retained inputs and records pairs of supplied
and receiving parameter positions. A forwarding call translates the pairs
through its actual arguments. For local storage the shared
[retained-reservation fallback](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/memory/planner/fallback.rs) links
the original allocation to its holder. If the key precedes the holder, the
common scope reserves storage before either construction. Possible retention
can delay physical reclamation on a duplicate path. It never delays the
required cleanup of the duplicate. Repeated sites without finite storage for
each live external identity are rejected. [Scalar insertion in a loop](../../stdlib/tests/map_loop.crb)
succeeds. The [struct-key loop](../../stdlib/tests/negative/map_repeated_key.crb)
currently stops at ownership validation, as recorded in STD-074.
No payload relocation or new
per-item address word is required.

## Verification

- Resolver and package tests exercise per-target identity, static and generic
  methods, private access, duplicate names, invalid declarations, module
  spoofing, missing methods and checking every target.
- The memory regression checks a retained constructor argument across a
  forwarded call with reordered arguments and separate bounded reservations.
- [Primitive calls](../../stdlib/tests/primitives.crb) exercise all 15 targets
  through a generic requirement. [Scalar keys](../../stdlib/tests/map.crb),
  [text and floating keys](../../stdlib/tests/map_primitive.crb) and
  [custom keys](../../stdlib/tests/map_key.crb) exercise native collision
  chains, replacement, cleanup and absence. Negative clients check a missing
  hash method and an incompatible receiver.

```sh
cargo test --lib extension
cargo test --lib inserted_constructor_inputs
cargo test --test packages primitive_extensions
cargo build
python3 stdlib/tests/run.py primitives map map_primitive map_key map_loop
```
