# Stage 118 — Checked descriptor narrowing and String ranges

## Which operation selects the bytes?

`text[a..b]` calls `text.range(a, b)`. The ordinary method in
[std::String](../../stdlib/src/string.crb) checks the active byte length and
both UTF-8 boundaries. Its successful path ends with

```corbo
return narrow(self, self.buffer.bytes[start..end]);
```

The result is a String. Selecting `[1..5]` from `"abcdef"` produces `"bcde"`.
Selecting `[1..3]` from that result produces `"cd"` starting at byte two of
the original allocation. The descriptors have independent bounds.

| Binding | First byte relative to original | Length | Capacity |
| --- | ---: | ---: | ---: |
| Original | 0 | 6 | Creation-time capacity |
| First result | 1 | 4 | 4 |
| Nested result | 2 | 2 | 2 |

An empty interval at a valid boundary has length and capacity zero.
Reversed endpoints, endpoints outside the active extent and cuts through
a UTF-8 encoding stop execution. The same check supplies `OutOfBounds` or
`NotCharBoundary` for `String.slice`, whose success type remains `[u8]`.
The compiler has no string encoding policy.

## Pipeline

1. The [grammar](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/corbo.ebnf) reserves `narrow` and accepts a place
   followed by a bracket interval. The CST builder preserves the syntax,
   span, owner and ordinary range call in `NarrowExpression`. Each endpoint
   occurs once. The result type unifies with the owner.
2. [Value typing](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/types/values.rs) checks the primitive byte-range
   call and compares the resolved root and field declarations. The sequence
   must belong to that owner. The saved field path starts at the owner and
   ends at `[u8]`. Each intervening struct has a single stored field and no
   custom cleanup. These restrictions prevent invented values for siblings
   and duplicate cleanup. An unrelated receiver of the same type fails.
3. [Flow lowering](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/ownership/lowering/protocols.rs) uses one
   `ByteRange` instruction. Its optional `NarrowDescriptor` carries a result
   shape, field path and slot for the interval acquisition. The owner operand
   identifies the enclosing value. Only the interval acquires storage.
4. [Ownership](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/ownership/evolving/scoped.rs) creates a definitive
   inline descriptor and attaches the existing interval acquisition to its
   binding. The selected owner stack keeps the exact predecessor. Derived
   bounds carry the backing identity down the inline path. Read restrictions
   propagate, growth is unavailable and retain cannot discard restitution.
   The [field assignment reproducer](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/docs/reproducers/std-string-range/descriptor.crb)
   still fails CORE-07.
5. The caller applies the declared source path. For a single exact sequence
   source in a same-type descriptor, it carries that position with dynamic
   bounds on the dependent branch. For `narrow(w.data, w.data.bytes[0..1])`,
   the input path is `w.data.bytes` and the path in the result starts at
   `bytes`. Siblings of `w.data` stay with `w`. A permitted independent return remains
   possible. A temporary initialization with `:=` requires proof on every
   actual exit that a named restitution origin exists. Local read restrictions
   cannot escape through a mutable signature.
6. The [memory planner](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/memory/planner/flow.rs) reserves one result
   descriptor. The saved selection supplies the backing. Constant evaluation
   has no additional operation. [Backend lowering](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/backend/lower.rs)
   verifies that each selected field is inline at offset zero and that the
   terminal type matches. The existing native `byte_range` writes into the
   planned result, checking the live source extent and binding only the
   selected bytes. No standalone interval descriptor or payload region is
   allocated. Ending a nested result restores its immediate predecessor.

## Precision and coverage

Direct constant intervals use the shared disjointness and empty-selection
rules. Across a method call, `from self.buffer.bytes` names the field
without specifying offsets. Even apparently disjoint calls on the same
source can conflict while a previous result lives. Other element types
require a corresponding primitive interval contract before they can use
this operation.

Keep the intermediate String alive when taking a nested range.

```corbo
let outer = source[1..4];
let inner = outer[1..3];
```

A direct chain such as `let inner = source[1..4][1..3];` currently fails
with `EscapingLocalTarget`. The first call creates a temporary descriptor
whose field is the second call's restitution target. That temporary ends
at the call boundary. The source clause permits independent returns,
so it alone cannot justify bypassing the intermediate descriptor. The
compiler preserves the rejection rather than dropping the obligation.

Run the following from the repository root.

```sh
cargo test --lib narrow
cargo test --test backend narrow
cargo build
python3 stdlib/tests/run.py string_range string text_owned vector_string
```

The [backend test](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/tests/support/backend_sequences.rs) writes through
disjoint mutable acquisitions, checks the original content after restitution
and counts endpoint evaluations. The [std client](../../stdlib/tests/string_range.crb)
compares backing addresses, verifies restored growth and tests both UTF-8
APIs. The runner checks five ownership rejections and runs the binary again
for each invalid range, requiring the range diagnostic.
