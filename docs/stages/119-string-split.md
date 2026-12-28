# Stage 119 — Nested caller-scoped construction and String.split

The [scope amendment](../design/caller-scoped-construction.md) is
**approved, to be challenged**. The design question is whether extracting
a constructor argument into a local should change the allowed scope.

## What changed for callers

[`String.split`](../../stdlib/src/string.crb) now returns `scope StringSplit`.
Code that declared the old `Split` result explicitly must change its type
or let the compiler infer it. The iterator temporarily acquires the String's
current byte interval, including when the receiver is a named range.

```corbo
{
    let parts = text.split(".");
    match parts.next() {
        Option::Some(piece) => { let size = piece.len(); },
        Option::None => {}
    }
}
text.push_str("!");
```

The [iterator](../../stdlib/src/text/pieces.crb) owns its Handle and scan
state definitively. The Handle keeps the acquisition of the original bytes
active. Each successful `next()` selects a bounded read-only `[u8]` on those
bytes. The piece must end before another call. Reaching `None` leaves the
iterator alive. Ending its scope restores the source even after early exit.

`SplitState` owns the separator bytes because a literal has no restitution
target. Its mutable cursor is separate from the read-only input. The standalone
`text::split` and `text::split_bytes` functions retain their independent
snapshot contract and share the same scanner.

## Compiler path

1. Existing syntax and saved call resolution identify the returned constructor,
   each argument's constructor declaration and the formal's `retain` flag.
   Ownership lowering propagates the direct result context only down those
   edges of a `scope` return. A named local, an ordinary helper call or a
   non-retained argument keeps its normal creation limit.
2. For a single declared source and one typed address, the saved call binding
   records the full path of inline struct fields from the result to the
   address. Applying the contract installs the acquisition in that field.
   The search excludes conditional variant payloads and sequence elements.
3. Each reachable return must prove that the nested address has a surviving
   target. The shared return checker follows guarded membership to the actual
   input to justify inherited read restrictions. A local target cannot escape,
   and a locally imposed read restriction cannot become an unqualified result.
4. Memory planning, constant evaluation, executable IR and C++ use the existing
   constructor, address and interval operations. The scope change affects
   creation limits. It adds no runtime promotion or payload relocation.

## Reproduction

```sh
cargo test --test packages scoped_handles
cargo build
python3 stdlib/tests/run.py --compiler target/debug/corboc string_split split split_public text_owned string_range string pool
```

The [factory](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/docs/reproducers/std-string-split/factory.crb) isolates the rule
from std text processing. Package tests exercise multiple retained layers,
mutable targets, rejected local and forwarded handles, and rejected local
targets. The [native client](../../stdlib/tests/string_split.crb) compares
piece addresses and capacities, covers UTF-8, adjacent and trailing delimiters,
and stops early on a named range. Negative clients check masked source use,
overlapping iterators, writes through a piece and advancing with a live piece.
